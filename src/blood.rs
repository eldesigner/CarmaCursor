use crate::config::Intensity;

pub const MAX_GPU_CAPSULES: usize = 3072;

const MAX_FLYING: usize = 320;
const MAX_DRIPS: usize = 340;
const MAX_TRAIL_NODES: usize = 12;
const GRAVITY: f32 = 1080.0;
const FLICK_SPEED_THRESHOLD: f32 = 580.0;
const FADE_DURATION: f32 = 2.2;

/// 48-byte GPU instance representing a tapered fluid blood capsule (drop, streak, or rivulet segment).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct GpuBloodCapsule {
    pub pos_a: [f32; 2],
    pub pos_b: [f32; 2],
    pub radius_a: f32,
    pub radius_b: f32,
    pub thickness: f32,
    pub coagulation: f32,
    pub seed: f32,
    pub wobble: f32,
    pub _pad: [f32; 2],
}

struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0xCAFE_BABE_DEAD_BEEF } else { seed },
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    fn f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u64 << 24) as f32)
    }

    fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.f32()
    }

    fn range_u32(&mut self, min: u32, max_inclusive: u32) -> u32 {
        if max_inclusive <= min {
            return min;
        }
        min + (self.next_u64() as u32 % (max_inclusive - min + 1))
    }
}

#[derive(Debug, Clone)]
pub struct FlyingDrop {
    pub x: f32,
    pub y: f32,
    pub prev_x: f32,
    pub prev_y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub flight_left: f32,
    pub ooze_on_splat: bool,
    pub seed: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct TrailNode {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
}

#[derive(Debug, Clone)]
pub struct ScreenDrip {
    pub x: f32,
    pub y: f32,
    /// Initial directional impact streak endpoint (before vertical gravity ooze takes over)
    pub splat_tail_x: f32,
    pub splat_tail_y: f32,
    pub splat_tail_r: f32,
    pub radius: f32,
    pub base_ooze_speed: f32,
    pub ooze_mass: f32,
    pub slip_phase: f32,
    pub meander_freq: f32,
    pub nodes: Vec<TrailNode>,
    pub dist_since_node: f32,
    pub age: f32,
    pub max_age: f32,
    pub seed: f32,
}

pub struct BloodSim {
    flying: Vec<FlyingDrop>,
    drips: Vec<ScreenDrip>,
    rng: Rng,
    last_move: Option<(i32, i32, u32)>,
    last_vel: Option<(f32, f32)>,
    flick_accum: f32,
    gpu_cache: Vec<GpuBloodCapsule>,
    active_bounds: Option<(i32, i32, i32, i32)>,
}

impl Default for BloodSim {
    fn default() -> Self {
        Self::new(0xC412_DA99_1997_3D01)
    }
}

impl BloodSim {
    pub fn new(seed: u64) -> Self {
        Self {
            flying: Vec::with_capacity(MAX_FLYING),
            drips: Vec::with_capacity(MAX_DRIPS),
            rng: Rng::new(seed),
            last_move: None,
            last_vel: None,
            flick_accum: 0.0,
            gpu_cache: Vec::with_capacity(1024),
            active_bounds: None,
        }
    }

    pub fn is_clean(&self) -> bool {
        self.flying.is_empty() && self.drips.is_empty()
    }

    pub fn clear(&mut self) {
        self.flying.clear();
        self.drips.clear();
        self.gpu_cache.clear();
        self.active_bounds = None;
        self.flick_accum = 0.0;
    }

    #[cfg(test)]
    pub fn flying_count(&self) -> usize {
        self.flying.len()
    }

    #[cfg(test)]
    pub fn drip_count(&self) -> usize {
        self.drips.len()
    }

    pub fn on_click(&mut self, mx: i32, my: i32, wrist_offset: (i32, i32), intensity: Intensity) {
        let wx = (mx + wrist_offset.0) as f32;
        let wy = (my + wrist_offset.1) as f32;
        let mult = intensity.multiplier();

        // 1. Heavy arterial globs pooling directly at the severed wrist stump and oozing down
        let heavy_count = ((self.rng.range_u32(3, 6) as f32) * mult).round().max(2.0) as u32;
        for _ in 0..heavy_count {
            let x = wx + self.rng.range_f32(-11.0, 11.0);
            let y = wy + self.rng.range_f32(-6.0, 12.0);
            let radius = self.rng.range_f32(5.2, 10.5);
            let seed = self.rng.range_f32(0.0, 100.0);
            let slip_phase = self.rng.range_f32(0.0, std::f32::consts::TAU);
            let meander_freq = self.rng.range_f32(1.4, 3.8);
            let base_ooze_speed = self.rng.range_f32(22.0, 56.0);
            let max_age = self.rng.range_f32(5.5, 10.5);

            let mut nodes = Vec::with_capacity(MAX_TRAIL_NODES);
            nodes.push(TrailNode {
                x,
                y,
                radius: radius * 0.72,
            });

            let splat_tail_x = x + self.rng.range_f32(-3.0, 3.0);
            let splat_tail_y = y - self.rng.range_f32(2.0, 6.0);

            self.push_drip(ScreenDrip {
                x,
                y,
                splat_tail_x,
                splat_tail_y,
                splat_tail_r: radius * 0.75,
                radius,
                base_ooze_speed,
                ooze_mass: 1.0,
                slip_phase,
                meander_freq,
                nodes,
                dist_since_node: 0.0,
                age: 0.0,
                max_age,
                seed,
            });
        }

        // 2. Pressurized arterial spurt cone from the severed wrist (oriented down-right + spread)
        let spurt_count = ((self.rng.range_u32(8, 16) as f32) * mult).round().max(4.0) as u32;
        for _ in 0..spurt_count {
            // Bias slightly along the wrist stump opening (~50 deg down-right) plus full radial spray
            let angle = if self.rng.f32() < 0.65 {
                self.rng.range_f32(0.25, 1.85)
            } else {
                self.rng.range_f32(0.0, std::f32::consts::TAU)
            };
            let speed = self.rng.range_f32(75.0, 420.0);
            let sx = wx + self.rng.range_f32(-8.0, 8.0);
            let sy = wy + self.rng.range_f32(-8.0, 8.0);
            let radius = self.rng.range_f32(2.4, 6.8);
            let drop = FlyingDrop {
                x: sx,
                y: sy,
                prev_x: sx,
                prev_y: sy,
                vx: angle.cos() * speed,
                vy: angle.sin() * speed - self.rng.range_f32(15.0, 95.0),
                radius,
                flight_left: self.rng.range_f32(0.06, 0.28),
                ooze_on_splat: radius > 3.6 && self.rng.f32() < 0.78,
                seed: self.rng.range_f32(0.0, 100.0),
            };
            self.push_flying(drop);
        }
    }

    pub fn on_move(
        &mut self,
        mx: i32,
        my: i32,
        time_ms: u32,
        wrist_offset: (i32, i32),
        intensity: Intensity,
    ) {
        let Some((px, py, pt)) = self.last_move else {
            self.last_move = Some((mx, my, time_ms));
            return;
        };

        let dt_ms = time_ms.wrapping_sub(pt);
        if dt_ms == 0 {
            return;
        }
        let dt = (dt_ms as f32) / 1000.0;
        let dx = (mx - px) as f32;
        let dy = (my - py) as f32;
        let vx = dx / dt;
        let vy = dy / dt;
        let speed = (vx * vx + vy * vy).sqrt();

        let whip = if let Some((pvx, pvy)) = self.last_vel {
            let p_speed = (pvx * pvx + pvy * pvy).sqrt();
            if p_speed > 320.0 && speed > 400.0 {
                let dot = (vx * pvx + vy * pvy) / (speed * p_speed);
                dot < 0.2
            } else {
                false
            }
        } else {
            false
        };

        self.last_move = Some((mx, my, time_ms));
        self.last_vel = Some((vx, vy));

        if dt > 0.25 {
            self.flick_accum = 0.0;
            return;
        }

        if speed >= FLICK_SPEED_THRESHOLD || whip {
            let mult = intensity.multiplier();
            let strength = ((speed - FLICK_SPEED_THRESHOLD).max(0.0) / 1200.0
                + if whip { 0.95 } else { 0.0 })
            .clamp(0.3, 2.8);
            self.flick_accum += strength * mult * (dt * 48.0).max(0.65);

            let count = (self.flick_accum.floor() as u32).min(10);
            self.flick_accum -= count as f32;

            let wx = (mx + wrist_offset.0) as f32;
            let wy = (my + wrist_offset.1) as f32;
            let base_angle = vy.atan2(vx);

            for _ in 0..count {
                let scatter = self.rng.range_f32(-0.78, 0.78);
                let angle = base_angle + scatter;
                let eject = (speed * 0.26).clamp(130.0, 680.0) * self.rng.range_f32(0.55, 1.35);
                let sx = wx + self.rng.range_f32(-8.0, 8.0);
                let sy = wy + self.rng.range_f32(-8.0, 8.0);
                let radius = self.rng.range_f32(2.3, 7.8);
                let drop = FlyingDrop {
                    x: sx,
                    y: sy,
                    prev_x: sx,
                    prev_y: sy,
                    vx: angle.cos() * eject,
                    vy: angle.sin() * eject,
                    radius,
                    flight_left: self.rng.range_f32(0.07, 0.32),
                    ooze_on_splat: radius > 3.8 && self.rng.f32() < 0.82,
                    seed: self.rng.range_f32(0.0, 100.0),
                };
                self.push_flying(drop);
            }
        } else {
            self.flick_accum = (self.flick_accum - dt * 2.2).max(0.0);
        }
    }

    pub fn update(&mut self, dt: f32, screen_bounds: (i32, i32, i32, i32)) {
        let dt = dt.clamp(0.0, 0.05);
        let (bx, by, bw, bh) = screen_bounds;
        let min_x = bx as f32;
        let min_y = by as f32;
        let max_x = (bx + bw - 1) as f32;
        let max_y = (by + bh - 1) as f32;

        let mut new_drips = Vec::new();
        let mut i = 0;
        while i < self.flying.len() {
            let mut drop = self.flying[i].clone();
            drop.prev_x = drop.x;
            drop.prev_y = drop.y;
            drop.vy += GRAVITY * dt;
            drop.vx *= (1.0 - 1.5 * dt).max(0.0);
            drop.x += drop.vx * dt;
            drop.y += drop.vy * dt;
            drop.flight_left -= dt;

            let hit_edge = drop.x <= min_x || drop.x >= max_x || drop.y >= max_y;
            if drop.flight_left <= 0.0 || hit_edge {
                self.flying.swap_remove(i);
                let sx = drop.x.clamp(min_x, max_x);
                let sy = drop.y.clamp(min_y, max_y);

                // Directional impact elongation along incoming velocity vector
                let imp_speed = (drop.vx * drop.vx + drop.vy * drop.vy).sqrt();
                let stretch = (imp_speed * 0.028).clamp(2.0, 22.0);
                let (dir_x, dir_y) = if imp_speed > 1.0 {
                    (drop.vx / imp_speed, drop.vy / imp_speed)
                } else {
                    (0.0, 1.0)
                };
                let tail_x = (sx - dir_x * stretch).clamp(min_x, max_x);
                let tail_y = (sy - dir_y * stretch).clamp(min_y, max_y);

                let base_ooze_speed = if drop.ooze_on_splat {
                    self.rng.range_f32(16.0, 48.0)
                } else {
                    0.0
                };

                let mut nodes = Vec::new();
                if drop.ooze_on_splat {
                    nodes.push(TrailNode {
                        x: sx,
                        y: sy,
                        radius: drop.radius * 0.52,
                    });
                }

                new_drips.push(ScreenDrip {
                    x: sx,
                    y: sy,
                    splat_tail_x: tail_x,
                    splat_tail_y: tail_y,
                    splat_tail_r: (drop.radius * 0.45).max(1.4),
                    radius: drop.radius * 1.12,
                    base_ooze_speed,
                    ooze_mass: 1.0,
                    slip_phase: self.rng.range_f32(0.0, std::f32::consts::TAU),
                    meander_freq: self.rng.range_f32(1.5, 4.2),
                    nodes,
                    dist_since_node: 0.0,
                    age: 0.0,
                    max_age: self.rng.range_f32(5.0, 9.5),
                    seed: drop.seed,
                });

                // High-velocity impacts spawn 1-2 tiny satellite micro-droplets nearby
                if imp_speed > 260.0 && drop.radius > 3.5 {
                    let sat_count = self.rng.range_u32(1, 2);
                    for _ in 0..sat_count {
                        let ang = dir_y.atan2(dir_x) + self.rng.range_f32(-0.65, 0.65);
                        let dist = drop.radius + self.rng.range_f32(4.0, 16.0);
                        let mx_sat = (sx + ang.cos() * dist).clamp(min_x, max_x);
                        let my_sat = (sy + ang.sin() * dist).clamp(min_y, max_y);
                        let r_sat = self.rng.range_f32(1.5, 3.0);
                        new_drips.push(ScreenDrip {
                            x: mx_sat,
                            y: my_sat,
                            splat_tail_x: mx_sat - ang.cos() * 2.5,
                            splat_tail_y: my_sat - ang.sin() * 2.5,
                            splat_tail_r: r_sat * 0.6,
                            radius: r_sat,
                            base_ooze_speed: 0.0,
                            ooze_mass: 0.0,
                            slip_phase: 0.0,
                            meander_freq: 1.0,
                            nodes: Vec::new(),
                            dist_since_node: 0.0,
                            age: 0.0,
                            max_age: self.rng.range_f32(4.0, 7.5),
                            seed: self.rng.range_f32(0.0, 100.0),
                        });
                    }
                }
            } else {
                self.flying[i] = drop;
                i += 1;
            }
        }

        for drip in new_drips {
            self.push_drip(drip);
        }

        // Update viscous slip-stick dripping down the glass
        for d in &mut self.drips {
            d.age += dt;
            if d.base_ooze_speed > 0.5 && d.ooze_mass > 0.08 && d.y < max_y {
                // Slip-stick surface tension modulation: pulses smoothly rather than robotic linear slide
                let pulse = 0.62 + 0.38 * (d.age * 3.4 + d.slip_phase).sin();
                let speed = d.base_ooze_speed * d.ooze_mass * pulse;
                let dy = speed * dt;
                // Subtle capillary meander on vertical glass
                let dx = (d.age * d.meander_freq + d.seed).sin() * (0.28 * dy);

                d.y = (d.y + dy).min(max_y);
                d.x = (d.x + dx).clamp(min_x, max_x);
                d.dist_since_node += dy;

                // Deposit mass into trailing rivulet & gradually coagulate
                d.ooze_mass = (d.ooze_mass - dt * 0.16).max(0.0);
                d.base_ooze_speed *= (1.0 - 0.14 * dt).max(0.0);

                if d.dist_since_node >= 14.0 {
                    d.dist_since_node = 0.0;
                    // Occasional slightly thicker liquid bead along the rivulet
                    let bead = 0.32 + 0.16 * ((d.nodes.len() as f32 * 2.1 + d.seed).sin().abs());
                    let node_r = (d.radius * bead).max(1.5);
                    if d.nodes.len() >= MAX_TRAIL_NODES {
                        // Keep anchor node 0 and compact middle node to preserve continuous top-to-head streak
                        d.nodes.remove(1);
                    }
                    d.nodes.push(TrailNode {
                        x: d.x,
                        y: d.y,
                        radius: node_r,
                    });
                }
            }
        }

        self.drips.retain(|d| d.age < d.max_age);
    }

    /// Packs all active droplets, impact splatters, and oozing rivulets into GPU capsules
    /// in overlay-local pixel coordinates (`screen_coord - (vx, vy)`), plus an optional
    /// `(left, top, right, bottom)` scissor bounding box in overlay coordinates.
    pub fn build_gpu_capsules(
        &mut self,
        vx: i32,
        vy: i32,
        vw: i32,
        vh: i32,
        droplet_scale: f32,
    ) -> (&[GpuBloodCapsule], Option<(i32, i32, i32, i32)>) {
        self.gpu_cache.clear();
        if self.is_clean() {
            self.active_bounds = None;
            return (&self.gpu_cache, None);
        }

        let ox = vx as f32;
        let oy = vy as f32;
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;

        let mut push_cap = |cap: GpuBloodCapsule| {
            if self.gpu_cache.len() >= MAX_GPU_CAPSULES {
                return;
            }
            let pad = cap.radius_a.max(cap.radius_b) * 1.75 + 6.0;
            min_x = min_x.min(cap.pos_a[0].min(cap.pos_b[0]) - pad);
            min_y = min_y.min(cap.pos_a[1].min(cap.pos_b[1]) - pad);
            max_x = max_x.max(cap.pos_a[0].max(cap.pos_b[0]) + pad);
            max_y = max_y.max(cap.pos_a[1].max(cap.pos_b[1]) + pad);
            self.gpu_cache.push(cap);
        };

        for d in &self.drips {
            let fade = drip_fade(d.age, d.max_age);
            if fade <= 0.005 {
                continue;
            }
            // Coagulation darkens fresh scarlet blood (0.0) into deep venous oxblood (0.88)
            let coag = (d.age / (d.max_age * 0.72)).clamp(0.0, 0.88);
            let r_head = d.radius * droplet_scale * (0.78 + 0.22 * fade);

            // 1. Initial impact splat body
            let splat_anchor = d.nodes.first().copied().unwrap_or(TrailNode {
                x: d.x,
                y: d.y,
                radius: r_head,
            });
            push_cap(GpuBloodCapsule {
                pos_a: [d.splat_tail_x - ox, d.splat_tail_y - oy],
                pos_b: [splat_anchor.x - ox, splat_anchor.y - oy],
                radius_a: d.splat_tail_r * droplet_scale,
                radius_b: (d.radius * 0.88) * droplet_scale,
                thickness: 0.95 * fade,
                coagulation: coag,
                seed: d.seed,
                wobble: 0.34,
                _pad: [0.0; 2],
            });

            // 2. Viscous rivulet trail segments connecting nodes down to the heavy meniscus head
            if !d.nodes.is_empty() {
                for pair in d.nodes.windows(2) {
                    let n0 = pair[0];
                    let n1 = pair[1];
                    push_cap(GpuBloodCapsule {
                        pos_a: [n0.x - ox, n0.y - oy],
                        pos_b: [n1.x - ox, n1.y - oy],
                        radius_a: (n0.radius * droplet_scale).max(1.3),
                        radius_b: (n1.radius * droplet_scale).max(1.3),
                        thickness: 0.72 * fade,
                        coagulation: (coag + 0.12).min(0.92),
                        seed: d.seed + 3.7,
                        wobble: 0.20,
                        _pad: [0.0; 2],
                    });
                }

                let last = d.nodes[d.nodes.len() - 1];
                push_cap(GpuBloodCapsule {
                    pos_a: [last.x - ox, last.y - oy],
                    pos_b: [d.x - ox, d.y - oy],
                    radius_a: (last.radius * droplet_scale).max(1.4),
                    radius_b: r_head * 0.82,
                    thickness: 0.88 * fade,
                    coagulation: coag,
                    seed: d.seed + 7.1,
                    wobble: 0.18,
                    _pad: [0.0; 2],
                });
            }

            // 3. Plump bulbous teardrop head pooling at bottom of drip
            push_cap(GpuBloodCapsule {
                pos_a: [d.x - ox, d.y - r_head * 0.25 - oy],
                pos_b: [d.x - ox, d.y + r_head * 0.18 - oy],
                radius_a: r_head * 0.78,
                radius_b: r_head,
                thickness: 1.35 * fade,
                coagulation: (coag * 0.85),
                seed: d.seed + 11.3,
                wobble: 0.24,
                _pad: [0.0; 2],
            });
        }

        // Airborne motion-stretched drops
        for f in &self.flying {
            let r = f.radius * droplet_scale;
            push_cap(GpuBloodCapsule {
                pos_a: [f.prev_x - ox, f.prev_y - oy],
                pos_b: [f.x - ox, f.y - oy],
                radius_a: r * 0.65,
                radius_b: r,
                thickness: 1.25,
                coagulation: 0.0,
                seed: f.seed,
                wobble: 0.14,
                _pad: [0.0; 2],
            });
        }

        let bounds = if self.gpu_cache.is_empty() {
            None
        } else {
            let left = (min_x.floor() as i32).clamp(0, vw);
            let top = (min_y.floor() as i32).clamp(0, vh);
            let right = (max_x.ceil() as i32).clamp(0, vw);
            let bottom = (max_y.ceil() as i32).clamp(0, vh);
            if right > left && bottom > top {
                Some((left, top, right, bottom))
            } else {
                None
            }
        };
        self.active_bounds = bounds;
        (&self.gpu_cache, bounds)
    }

    fn push_flying(&mut self, drop: FlyingDrop) {
        if self.flying.len() >= MAX_FLYING {
            self.flying.remove(0);
        }
        self.flying.push(drop);
    }

    fn push_drip(&mut self, drip: ScreenDrip) {
        if self.drips.len() >= MAX_DRIPS {
            self.drips.remove(0);
        }
        self.drips.push(drip);
    }
}

fn drip_fade(age: f32, max_age: f32) -> f32 {
    let remaining = max_age - age;
    if remaining <= 0.0 {
        0.0
    } else if remaining >= FADE_DURATION {
        1.0
    } else {
        let t = (remaining / FADE_DURATION).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_spawns_arterial_globs_and_gpu_capsules() {
        let mut sim = BloodSim::new(42);
        sim.on_click(300, 300, (70, 75), Intensity::Medium);
        assert!(sim.drip_count() >= 3);
        assert!(sim.flying_count() >= 8);

        let (caps, bounds) = sim.build_gpu_capsules(0, 0, 1920, 1080, 1.0);
        assert!(!caps.is_empty());
        assert!(bounds.is_some());
    }

    #[test]
    fn fast_flick_emits_centrifugal_drops() {
        let mut sim = BloodSim::new(7);
        sim.on_move(200, 200, 1000, (60, 60), Intensity::Medium);
        sim.on_move(290, 200, 1016, (60, 60), Intensity::Medium);
        assert!(sim.flying_count() > 0);
    }

    #[test]
    fn viscous_drips_ooze_downward_and_fade_clean() {
        let mut sim = BloodSim::new(99);
        sim.on_click(400, 400, (60, 60), Intensity::Medium);
        let initial_y = sim.drips[0].y;

        for _ in 0..40 {
            sim.update(0.05, (0, 0, 1920, 1080));
        }
        assert!(
            sim.drips[0].y > initial_y,
            "expected slip-stick ooze downward: {} -> {}",
            initial_y,
            sim.drips[0].y
        );

        for _ in 0..300 {
            sim.update(0.05, (0, 0, 1920, 1080));
        }
        assert!(sim.is_clean());
    }
}
