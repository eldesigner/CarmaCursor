// ============================================================================
// CarmaCursor — Direct3D 11 HLSL Shaders
// 1. Pass 1: Tapered Metaball Fluid Blood Heightfield (VS_Splat / PS_Splat)
// 2. Pass 2: Beer-Lambert + GGX Liquid Meniscus Blood Resolve (VS_Fullscreen / PS_BloodResolve)
// 3. Pass 3: Raymarched 3D Sculpted Severed Hand with SSS & Dynamic Physics (VS_HandQuad / PS_Hand3D)
// ============================================================================

cbuffer SceneCB : register(b0)
{
    float2 gScreenSize;      // overlay (vw, vh) or offscreen bake target size
    float2 gInvScreenSize;   // (1/vw, 1/vh)
    float2 gHandQuadOrigin;  // top-left pixel of 3D hand quad in target space
    float2 gHandQuadSize;    // width/height of 3D hand quad in pixels
    float  gHandPitch;       // dynamic 3D inertia pitch (radians)
    float  gHandRoll;        // dynamic 3D inertia roll (radians)
    float  gClickAnim;       // 0..1 click finger-flex & wrist squeeze
    float  gTime;            // elapsed seconds for subtle arterial wet pulse
    float3 gBloodBright;     // bright fresh arterial color (sRGB)
    float  gBakeMode;        // 0.0 = live overlay (with desktop drop shadow), 1.0 = supersampled HCURSOR/icon bake
    float3 gBloodDeep;       // deeper pooled / coagulated core color (sRGB)
    float  _pad0;
};

struct GpuBloodCapsule
{
    float2 posA;
    float2 posB;
    float  radiusA;
    float  radiusB;
    float  thickness;
    float  coagulation;
    float  seed;
    float  wobble;
    float2 _pad;
};

StructuredBuffer<GpuBloodCapsule> gCapsules : register(t0);
Texture2D<float4>                 gFluidTex : register(t1);
SamplerState                      gLinearClamp : register(s0);

// ----------------------------------------------------------------------------
// Procedural Hash & FBM Noise Utilities
// ----------------------------------------------------------------------------
float hash21(float2 p)
{
    p = frac(p * float2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return frac(p.x * p.y);
}

float noise2D(float2 p)
{
    float2 i = floor(p);
    float2 f = frac(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + float2(1.0, 0.0));
    float c = hash21(i + float2(0.0, 1.0));
    float d = hash21(i + float2(1.0, 1.0));
    return lerp(lerp(a, b, u.x), lerp(c, d, u.x), u.y);
}

float fbm2D(float2 p)
{
    float v = 0.0;
    float a = 0.5;
    v += a * noise2D(p); p *= 2.03; a *= 0.5;
    v += a * noise2D(p); p *= 2.07; a *= 0.5;
    v += a * noise2D(p);
    return v;
}

float hash31(float3 p)
{
    p = frac(p * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return frac((p.x + p.y) * p.z);
}

float noise3D(float3 p)
{
    float3 i = floor(p);
    float3 f = frac(p);
    float3 u = f * f * (3.0 - 2.0 * f);

    float n000 = hash31(i + float3(0, 0, 0));
    float n100 = hash31(i + float3(1, 0, 0));
    float n010 = hash31(i + float3(0, 1, 0));
    float n110 = hash31(i + float3(1, 1, 0));
    float n001 = hash31(i + float3(0, 0, 1));
    float n101 = hash31(i + float3(1, 0, 1));
    float n011 = hash31(i + float3(0, 1, 1));
    float n111 = hash31(i + float3(1, 1, 1));

    float nx00 = lerp(n000, n100, u.x);
    float nx10 = lerp(n010, n110, u.x);
    float nx01 = lerp(n001, n101, u.x);
    float nx11 = lerp(n011, n111, u.x);
    float nxy0 = lerp(nx00, nx10, u.y);
    float nxy1 = lerp(nx01, nx11, u.y);
    return lerp(nxy0, nxy1, u.z);
}

float fbm3D(float3 p)
{
    float v = 0.0;
    v += 0.500 * noise3D(p); p *= 2.05;
    v += 0.250 * noise3D(p); p *= 2.09;
    v += 0.125 * noise3D(p);
    return v;
}

// ============================================================================
// PASS 1: Tapered Metaball Fluid Splatting into R16G16B16A16_FLOAT
// ============================================================================
struct VS_SplatOut
{
    float4 pos       : SV_Position;
    float2 pixelPos  : TEXCOORD0;
    nointerpolation uint instId : TEXCOORD1;
};

VS_SplatOut VS_Splat(uint vertId : SV_VertexID, uint instId : SV_InstanceID)
{
    GpuBloodCapsule c = gCapsules[instId];

    float2 delta = c.posB - c.posA;
    float len = length(delta);
    float2 dir = (len > 0.001) ? (delta / len) : float2(0.0, 1.0);
    float2 perp = float2(-dir.y, dir.x);

    float maxR = max(c.radiusA, c.radiusB) * (1.0 + c.wobble * 1.45) + 3.0;

    // 2 triangles (6 vertices) covering the oriented capsule bounding box
    float2 corner;
    if (vertId == 0) corner = float2(0.0, -1.0);
    else if (vertId == 1) corner = float2(1.0, -1.0);
    else if (vertId == 2) corner = float2(0.0,  1.0);
    else if (vertId == 3) corner = float2(0.0,  1.0);
    else if (vertId == 4) corner = float2(1.0, -1.0);
    else corner = float2(1.0, 1.0);

    float2 along = (corner.x < 0.5) ? (c.posA - dir * maxR) : (c.posB + dir * maxR);
    float2 worldPx = along + perp * (corner.y * maxR);

    float2 ndc;
    ndc.x = (worldPx.x * gInvScreenSize.x) * 2.0 - 1.0;
    ndc.y = 1.0 - (worldPx.y * gInvScreenSize.y) * 2.0;

    VS_SplatOut o;
    o.pos = float4(ndc, 0.0, 1.0);
    o.pixelPos = worldPx;
    o.instId = instId;
    return o;
}

float4 PS_Splat(VS_SplatOut i) : SV_Target
{
    GpuBloodCapsule c = gCapsules[i.instId];

    float2 ab = c.posB - c.posA;
    float ab2 = dot(ab, ab);
    float t = (ab2 > 1e-4) ? saturate(dot(i.pixelPos - c.posA, ab) / ab2) : 0.0;
    float2 closest = c.posA + ab * t;

    float r = max(lerp(c.radiusA, c.radiusB, t), 0.75);
    float dist = length(i.pixelPos - closest);

    // Organic liquid edge distortion via seeded 2D FBM
    float2 nCoord = (i.pixelPos / max(r * 0.85, 2.5)) + float2(c.seed, c.seed * 1.37);
    float n = fbm2D(nCoord) - 0.48;
    float warpedR = r * (1.0 + c.wobble * n);

    float rn = dist / max(warpedR, 0.5);
    if (rn >= 1.0)
    {
        discard;
    }

    // Plump spherical-cap liquid meniscus kernel for smooth metaball surface tension
    float dome = pow(saturate(1.0 - rn * rn), 0.72);
    float h = c.thickness * dome;
    return float4(h, h * c.coagulation, 0.0, 1.0);
}

// ============================================================================
// PASS 2: Beer-Lambert + GGX Liquid Meniscus Blood Resolve
// ============================================================================
struct VS_QuadOut
{
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};

VS_QuadOut VS_Fullscreen(uint vertId : SV_VertexID)
{
    // Fullscreen triangle (vertId 0, 1, 2)
    float2 uv = float2((vertId << 1) & 2, vertId & 2);
    VS_QuadOut o;
    o.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.uv = uv;
    return o;
}

float sampleHeight(float2 uv)
{
    return gFluidTex.SampleLevel(gLinearClamp, uv, 0).r;
}

float4 PS_BloodResolve(VS_QuadOut i) : SV_Target
{
    float4 center = gFluidTex.SampleLevel(gLinearClamp, i.uv, 0);
    float hRaw = center.r;

    // Subtle dark contact shadow cast on the monitor glass just below-right of thick blood drops
    float hShadow = sampleHeight(i.uv - float2(2.2, 3.4) * gInvScreenSize);
    float shadowMask = smoothstep(0.18, 0.75, hShadow) * 0.28;

    const float H_THRESH = 0.14;
    if (hRaw < H_THRESH - 0.03)
    {
        if (shadowMask <= 0.002)
        {
            discard;
        }
        return float4(0.0, 0.0, 0.0, shadowMask);
    }

    float edgeAlpha = smoothstep(H_THRESH - 0.025, H_THRESH + 0.035, hRaw);
    float depth = max(hRaw - H_THRESH, 0.0);
    float coag = saturate(center.g / max(hRaw, 1e-4));

    // Multi-scale finite differences scaled to form a plump hemispherical 3D liquid meniscus dome
    float2 dx1 = float2(1.5 * gInvScreenSize.x, 0.0);
    float2 dy1 = float2(0.0, 1.5 * gInvScreenSize.y);
    float2 dx2 = float2(4.0 * gInvScreenSize.x, 0.0);
    float2 dy2 = float2(0.0, 4.0 * gInvScreenSize.y);

    float gx = (sampleHeight(i.uv + dx1) - sampleHeight(i.uv - dx1)) * 0.62
             + (sampleHeight(i.uv + dx2) - sampleHeight(i.uv - dx2)) * 0.38;
    float gy = (sampleHeight(i.uv + dy1) - sampleHeight(i.uv - dy1)) * 0.62
             + (sampleHeight(i.uv + dy2) - sampleHeight(i.uv - dy2)) * 0.38;

    // Subtle internal viscous ripple
    float2 px = i.uv * gScreenSize;
    float micro = (fbm2D(px * 0.11) - 0.5) * 0.07 * saturate(depth);
    float3 N = normalize(float3(-(gx * 8.2 + micro), -(gy * 8.2 + micro), 1.0));
    float3 V = float3(0.0, 0.0, 1.0);

    // Perceptual sRGB liquid blood absorption & translucency:
    // Thin margins glow with vivid gBloodBright; thicker centers & drying drops deepen smoothly toward gBloodDeep
    // without ever crushing into near-black values on UNORM desktop targets.
    float poolFactor = saturate(depth * 0.55 + coag * 0.55);
    float3 bodyCol = lerp(gBloodBright, gBloodDeep, poolFactor);

    float NdotL_key = saturate(dot(N, normalize(float3(-0.45, -0.55, 0.70))));
    float domeShade = lerp(0.76, 1.12, NdotL_key);

    // Translucent bright rim glow where liquid layer is thin
    float thinRim = exp(-depth * 2.2);
    float3 bloodAlbedo = bodyCol * domeShade + gBloodBright * (0.24 * thinRim * (1.0 - coag * 0.45));

    // Gentle meniscus contour at grazing angles so 3D droplets pop cleanly on both light & dark themes
    float NdotV = saturate(dot(N, V));
    float rimContour = lerp(0.70, 1.0, pow(NdotV, 0.48));
    bloodAlbedo = bloodAlbedo * rimContour + gBloodBright * (0.16 * pow(1.0 - NdotV, 2.8));

    // Wet GGX Microfacet Specular (dual studio reflections for crisp liquid glints on curved domes)
    float roughness = lerp(0.085, 0.23, coag);
    float a = roughness * roughness;
    float a2 = a * a;

    float3 L1 = normalize(float3(-0.42, -0.50, 0.76));
    float3 H1 = normalize(L1 + V);
    float NdotH1 = saturate(dot(N, H1));
    float denom1 = NdotH1 * NdotH1 * (a2 - 1.0) + 1.0;
    float D1 = a2 / max(3.14159265 * denom1 * denom1, 1e-4);

    float3 L2 = normalize(float3(0.45, -0.24, 0.86));
    float3 H2 = normalize(L2 + V);
    float NdotH2 = saturate(dot(N, H2));
    float denom2 = NdotH2 * NdotH2 * (a2 * 2.4 - 1.0) + 1.0;
    float D2 = (a2 * 2.4) / max(3.14159265 * denom2 * denom2, 1e-4);

    float fresnel = 0.045 + (1.0 - 0.045) * pow(1.0 - NdotV, 4.5);
    float spec = (D1 * 0.44 * saturate(dot(N, L1)) + D2 * 0.12 * saturate(dot(N, L2))) * (0.45 + 0.55 * fresnel);
    float3 specColor = float3(1.0, 0.97, 0.96) * min(spec, 1.45) * edgeAlpha;

    // Liquid opacity: thin ruby smears are semi-translucent (~0.78), thick drops are rich & solid (~0.985)
    float liquidOpacity = lerp(0.78, 0.988, saturate(depth * 1.45)) * edgeAlpha;

    // Composite blood over soft glass contact shadow (premultiplied alpha output)
    float invBlood = 1.0 - liquidOpacity;
    float outAlpha = saturate(liquidOpacity + shadowMask * invBlood + saturate(max(specColor.r, specColor.g) * 0.45));
    float3 premulRgb = bloodAlbedo * liquidOpacity + specColor;
    return float4(saturate(premulRgb), outAlpha);
}

// ============================================================================
// PASS 3: Sculpted 3D Severed Hand Model (Raymarched Anatomical SDF + SSS + Gore)
// ============================================================================
static const float MAT_SKIN  = 1.0;
static const float MAT_NAIL  = 2.0;
static const float MAT_BONE  = 3.0;
static const float MAT_FLESH = 4.0;
static const float MAT_BLOOD = 5.0;

// Canonical fingertip position in local hand space (+Y points along extended index finger)
static const float3 LOCAL_FINGERTIP = float3(-0.22, 1.05, 0.03);

VS_QuadOut VS_HandQuad(uint vertId : SV_VertexID)
{
    float2 uv;
    if (vertId == 0) uv = float2(0.0, 0.0);
    else if (vertId == 1) uv = float2(1.0, 0.0);
    else if (vertId == 2) uv = float2(0.0, 1.0);
    else if (vertId == 3) uv = float2(0.0, 1.0);
    else if (vertId == 4) uv = float2(1.0, 0.0);
    else uv = float2(1.0, 1.0);

    float2 px = gHandQuadOrigin + uv * gHandQuadSize;
    float2 ndc = float2((px.x * gInvScreenSize.x) * 2.0 - 1.0, 1.0 - (px.y * gInvScreenSize.y) * 2.0);

    VS_QuadOut o;
    o.pos = float4(ndc, 0.0, 1.0);
    o.uv = uv;
    return o;
}

float smin(float a, float b, float k)
{
    float h = saturate(0.5 + 0.5 * (b - a) / max(k, 1e-4));
    return lerp(b, a, h) - k * h * (1.0 - h);
}

float smax(float a, float b, float k)
{
    return -smin(-a, -b, k);
}

float sdTaperedCapsule(float3 p, float3 a, float3 b, float ra, float rb)
{
    float3 ba = b - a;
    float l2 = dot(ba, ba);
    float t = (l2 > 1e-5) ? saturate(dot(p - a, ba) / l2) : 0.0;
    return length(p - (a + ba * t)) - lerp(ra, rb, t);
}

float sdEllipsoid(float3 p, float3 r)
{
    float k0 = length(p / r);
    float k1 = length(p / (r * r));
    return (k0 > 1e-5) ? (k0 * (k0 - 1.0) / max(k1, 1e-5)) : -min(r.x, min(r.y, r.z));
}

float3 rotX(float3 p, float a)
{
    float s = sin(a), c = cos(a);
    return float3(p.x, c * p.y - s * p.z, s * p.y + c * p.z);
}

float3 rotY(float3 p, float a)
{
    float s = sin(a), c = cos(a);
    return float3(c * p.x + s * p.z, p.y, -s * p.x + c * p.z);
}

float3 rotZ(float3 p, float a)
{
    float s = sin(a), c = cos(a);
    return float3(c * p.x - s * p.y, s * p.x + c * p.y, p.z);
}

// Transforms world-space ray point into canonical local 3D hand space,
// pivoting dynamic inertia tilt around the pointing index fingertip so the
// cursor hotspot remains 100% locked to the exact mouse coordinate.
float3 worldToHandLocal(float3 pWorld)
{
    // Screen hotspot sits at UV (0.125, 0.125) -> world (-0.90, +0.90, 0.0)
    float3 worldHotspot = float3(-0.90, 0.90, 0.0);
    float3 rel = pWorld - worldHotspot;

    // Inverse dynamic inertia pitch & roll around hotspot
    rel = rotY(rel, -gHandRoll);
    rel = rotX(rel, -gHandPitch);

    // Base dramatic 3/4 dorsal camera presentation:
    // +42 deg Z so index finger points top-left, slight X/Y tilt so dorsal knuckles & severed wrist cross-section both show in 3D
    rel = rotX(rel, -0.24);
    rel = rotY(rel, 0.30);
    rel = rotZ(rel, -0.76);

    return rel + LOCAL_FINGERTIP;
}

// Evaluates 3D sculpted severed hand SDF: returns float2(distance, materialId)
float2 mapHand(float3 pWorld, bool detailed)
{
    // Fast bounding sphere reject in local space
    float3 p = worldToHandLocal(pWorld);
    float bound = length(p - float3(0.02, 0.15, -0.05)) - 1.25;
    if (bound > 0.15)
    {
        return float2(bound, MAT_SKIN);
    }

    float click = gClickAnim;

    // --- 1. Sculpted Dorsal Palm, Metacarpals & Forearm Wrist Stump ---
    // Upper palm across MCP knuckles
    float dPalm = sdEllipsoid(p - float3(0.03, 0.06, -0.02), float3(0.35, 0.34, 0.135));
    // Concave palmar hollow underneath (-Z) and convex dorsal arch (+Z)
    float dHollow = sdEllipsoid(p - float3(0.02, 0.05, -0.17), float3(0.25, 0.25, 0.10));
    dPalm = smax(dPalm, -dHollow, 0.06);

    // Thenar eminence (fleshy thumb base muscle) & hypothenar outer edge pad
    float dThenar = sdTaperedCapsule(p, float3(-0.18, -0.16, -0.03), float3(-0.34, 0.14, -0.07), 0.135, 0.105);
    float dHypo   = sdTaperedCapsule(p, float3(0.22, -0.16, -0.02), float3(0.30, 0.22, -0.02), 0.115, 0.095);
    dPalm = smin(dPalm, dThenar, 0.08);
    dPalm = smin(dPalm, dHypo, 0.07);

    // Tapering wrist cylinder extending back to amputation plane
    float squeeze = 1.0 - 0.05 * click;
    float dWrist = sdTaperedCapsule(p, float3(0.01, -0.12, -0.01), float3(0.01, -0.72, 0.02), 0.235 * squeeze, 0.205 * squeeze);
    float dSkin = smin(dPalm, dWrist, 0.11);

    // Four subtle dorsal extensor tendon ridges running from wrist to MCP knuckles
    if (detailed && p.z > 0.0 && p.y > -0.25 && p.y < 0.36)
    {
        float tendonMask = saturate((p.y + 0.25) * 2.2) * saturate((0.36 - p.y) * 3.0) * saturate(p.z * 8.0);
        float ridges = exp(-pow((p.x + 0.21) * 22.0, 2.0))
                     + exp(-pow((p.x + 0.04) * 22.0, 2.0))
                     + exp(-pow((p.x - 0.13) * 22.0, 2.0))
                     + exp(-pow((p.x - 0.28) * 22.0, 2.0));
        dSkin -= 0.010 * ridges * tendonMask;
    }

    // --- 2. Articulated Pointing Index Finger (flexes downward on click!) ---
    float3 idxMcp = float3(-0.22, 0.32, 0.02);
    float idxBend1 = 0.05 + 0.24 * click;
    float idxBend2 = 0.06 + 0.20 * click;
    float3 idxPip = idxMcp + float3(0.0, 0.31 * cos(idxBend1), -0.31 * sin(idxBend1));
    float3 idxDip = idxPip + float3(0.0, 0.23 * cos(idxBend1 + idxBend2), -0.23 * sin(idxBend1 + idxBend2));
    float3 idxTip = idxDip + float3(0.0, 0.19 * cos(idxBend1 + idxBend2 * 1.3), -0.19 * sin(idxBend1 + idxBend2 * 1.3));

    float dIdx1 = sdTaperedCapsule(p, idxMcp, idxPip, 0.096, 0.084);
    float dIdx2 = sdTaperedCapsule(p, idxPip, idxDip, 0.082, 0.072);
    float dIdx3 = sdTaperedCapsule(p, idxDip, idxTip, 0.070, 0.056);
    float dIdx = smin(smin(dIdx1, dIdx2, 0.035), dIdx3, 0.03);
    // Subtle MCP & PIP knuckle prominences
    dIdx = smin(dIdx, length(p - (idxMcp + float3(0.0, 0.0, 0.025))) - 0.095, 0.04);
    dIdx = smin(dIdx, length(p - (idxPip + float3(0.0, 0.0, 0.016))) - 0.080, 0.03);
    dSkin = smin(dSkin, dIdx, 0.065);

    // Index Fingernail plate (keratin, positioned naturally near distal tip)
    float3 nailCenter = lerp(idxDip, idxTip, 0.66) + float3(0.0, 0.0, 0.044);
    float3 pn = rotX(p - nailCenter, idxBend1 + idxBend2);
    float dNail = sdEllipsoid(pn, float3(0.041, 0.058, 0.017));

    // --- 3. Curled Middle, Ring & Pinky Fingers (clench tighter on click) ---
    float clench = 0.14 * click;

    // Middle finger
    float3 midMcp = float3(-0.04, 0.35, 0.03);
    float3 midPip = midMcp + float3(0.01, 0.25, -0.14 - clench * 0.4);
    float3 midDip = midPip + float3(0.01, 0.04, -0.22 - clench * 0.3);
    float3 midTip = midDip + float3(0.01, -0.14, -0.12);
    float dMid = smin(
        sdTaperedCapsule(p, midMcp, midPip, 0.098, 0.085),
        smin(sdTaperedCapsule(p, midPip, midDip, 0.083, 0.072), sdTaperedCapsule(p, midDip, midTip, 0.070, 0.056), 0.03),
        0.035);
    dMid = smin(dMid, length(p - (midMcp + float3(0.0, 0.0, 0.03))) - 0.098, 0.04);
    dSkin = smin(dSkin, dMid, 0.055);

    // Ring finger
    float3 rngMcp = float3(0.14, 0.32, 0.02);
    float3 rngPip = rngMcp + float3(0.01, 0.21, -0.16 - clench * 0.4);
    float3 rngDip = rngPip + float3(0.0, 0.01, -0.20 - clench * 0.3);
    float3 rngTip = rngDip + float3(-0.01, -0.14, -0.10);
    float dRng = smin(
        sdTaperedCapsule(p, rngMcp, rngPip, 0.092, 0.080),
        smin(sdTaperedCapsule(p, rngPip, rngDip, 0.078, 0.068), sdTaperedCapsule(p, rngDip, rngTip, 0.065, 0.052), 0.03),
        0.035);
    dRng = smin(dRng, length(p - (rngMcp + float3(0.0, 0.0, 0.026))) - 0.092, 0.04);
    dSkin = smin(dSkin, dRng, 0.055);

    // Pinky finger
    float3 pnkMcp = float3(0.29, 0.25, 0.00);
    float3 pnkPip = pnkMcp + float3(0.02, 0.16, -0.14 - clench * 0.4);
    float3 pnkDip = pnkPip + float3(0.0, -0.01, -0.16 - clench * 0.3);
    float3 pnkTip = pnkDip + float3(-0.02, -0.11, -0.08);
    float dPnk = smin(
        sdTaperedCapsule(p, pnkMcp, pnkPip, 0.080, 0.069),
        smin(sdTaperedCapsule(p, pnkPip, pnkDip, 0.067, 0.058), sdTaperedCapsule(p, pnkDip, pnkTip, 0.055, 0.045), 0.025),
        0.03);
    dPnk = smin(dPnk, length(p - (pnkMcp + float3(0.0, 0.0, 0.022))) - 0.080, 0.035);
    dSkin = smin(dSkin, dPnk, 0.05);

    // --- 4. Articulated Thumb ---
    float3 thbCmc = float3(-0.30, 0.02, -0.05);
    float3 thbMcp = float3(-0.43, 0.22, -0.07);
    float3 thbIp  = float3(-0.45, 0.41, -0.06);
    float3 thbTip = float3(-0.39, 0.56, -0.04 - 0.06 * click);
    float dThumb = smin(
        sdTaperedCapsule(p, thbCmc, thbMcp, 0.112, 0.094),
        smin(sdTaperedCapsule(p, thbMcp, thbIp, 0.092, 0.080), sdTaperedCapsule(p, thbIp, thbTip, 0.078, 0.064), 0.035),
        0.045);
    dSkin = smin(dSkin, dThumb, 0.07);

    // Subtle transverse knuckle skin creases on dorsal fingers
    if (detailed && p.z > 0.01)
    {
        float creasePip = exp(-pow((length(p.xy - idxPip.xy) - 0.01) * 32.0, 2.0))
                        + exp(-pow((length(p.xy - idxDip.xy) - 0.01) * 36.0, 2.0));
        dSkin += 0.0045 * creasePip * saturate(p.z * 12.0);
    }

    // --- 5. Gruesome Jagged Amputation Cut, Torn Muscle, Radius/Ulna Bones & Blood Glob ---
    bool nearWound = detailed && (p.y < -0.34);
    float cutNoise = nearWound ? (noise3D(p * 8.0) - 0.5) * 0.065 + (noise3D(p * 17.0) - 0.5) * 0.025 : 0.0;
    // Oblique cut tilted slightly toward +Z so the cross-section faces the viewer
    float cutPlane = (-0.54 + 0.18 * p.z - p.y) + cutNoise;

    // Outer skin terminates slightly earlier than muscle, forming a peeled ragged skin cuff
    float skinCut = cutPlane + 0.038;
    float dSeveredSkin = smax(dSkin, skinCut, 0.024);

    // Recessed torn muscle core inside the wrist cross-section
    float muscleNoise = nearWound ? (noise3D(p * 19.0 + 4.2) - 0.5) * 0.030 : 0.0;
    float dMuscleCore = smax(dWrist + 0.024 + muscleNoise, cutPlane - 0.015, 0.03);

    // Two irregular fractured forearm bones (Radius & Ulna) protruding from torn muscle
    float boneChip = nearWound ? (noise3D(p * 22.0 + 1.7) - 0.5) * 0.022 : 0.0;
    float3 radBase = float3(-0.082, -0.46, 0.012);
    float3 radEnd  = float3(-0.088, -0.655, 0.026);
    float dRadius  = sdTaperedCapsule(p, radBase, radEnd, 0.064, 0.056) + boneChip * 0.35;
    // Jagged oblique bone fracture face + recessed marrow cavity
    dRadius = smax(dRadius, (-0.648 + 0.22 * p.x + 0.16 * p.z - p.y) + boneChip, 0.010);
    float dRadMarrow = length(p - float3(-0.088, -0.645, 0.026)) - 0.035;
    dRadius = smax(dRadius, -dRadMarrow, 0.008);

    float3 ulnBase = float3(0.102, -0.46, 0.008);
    float3 ulnEnd  = float3(0.108, -0.620, 0.020);
    float dUlna    = sdTaperedCapsule(p, ulnBase, ulnEnd, 0.046, 0.042) + boneChip * 0.35;
    dUlna = smax(dUlna, (-0.614 - 0.18 * p.x + 0.14 * p.z - p.y) + boneChip, 0.009);
    float dUlnMarrow = length(p - float3(0.108, -0.612, 0.020)) - 0.024;
    dUlna = smax(dUlna, -dUlnMarrow, 0.007);

    float dBones = min(dRadius, dUlna);

    // Organic wet arterial blood tendrils & hanging droplet at lower lip of the severed stump
    float pulse = 0.015 * sin(gTime * 3.2) + 0.035 * click;
    float3 dripStart = float3(0.01, -0.56, -0.04);
    float3 dripEnd   = float3(0.04, -0.715 - pulse, -0.07);
    float dBloodGlob = sdTaperedCapsule(p, dripStart, dripEnd, 0.068, 0.044 + 0.016 * click);
    // Irregular wet blood clots clinging around the ragged muscle & bone roots
    float dBloodPool = sdEllipsoid(p - float3(-0.01, -0.565, 0.00), float3(0.175, 0.055, 0.115)) + boneChip * 0.8;
    float dBlood = smin(dBloodGlob, dBloodPool, 0.04);

    // Resolve closest surface & material ID
    float2 res = float2(dSeveredSkin, MAT_SKIN);

    // Inset fingernail only where it slightly protrudes/meets dorsal fingertip
    if (dNail < res.x + 0.004 && dIdx3 < 0.03)
    {
        float dNailMerged = smin(res.x, dNail, 0.008);
        if (dNail < res.x + 0.002)
        {
            res = float2(dNailMerged, MAT_NAIL);
        }
    }

    if (dMuscleCore < res.x)
    {
        res = float2(dMuscleCore, MAT_FLESH);
    }
    else
    {
        res.x = smin(res.x, dMuscleCore, 0.015);
    }

    if (dBlood < res.x)
    {
        res = float2(smin(res.x, dBlood, 0.025), MAT_BLOOD);
    }

    if (dBones < res.x)
    {
        // Marrow hollow interior gets dark bloody marrow material
        float marrowDist = min(dRadMarrow, dUlnMarrow);
        float mat = (marrowDist < 0.012) ? MAT_BLOOD : MAT_BONE;
        res = float2(dBones, mat);
    }

    // Blood stain creeping slightly up the skin near the severed cuff
    if (nearWound && res.y == MAT_SKIN && cutPlane > -0.10)
    {
        float stain = noise3D(p * 12.0);
        if (cutPlane + stain * 0.08 > -0.045)
        {
            res.y = MAT_BLOOD;
        }
    }

    return res;
}

float3 calcHandNormal(float3 p)
{
    const float e = 0.0022;
    float3 n = float3(0.0, 0.0, 0.0);
    [loop]
    for (int i = 0; i < 4; i++)
    {
        float3 k = float3(
            ((i == 0 || i == 3) ? 1.0 : -1.0),
            ((i == 2 || i == 3) ? 1.0 : -1.0),
            ((i == 1 || i == 3) ? 1.0 : -1.0)
        );
        n += k * mapHand(p + k * e, true).x;
    }
    return normalize(n);
}

float calcHandAO(float3 pos, float3 nor)
{
    float occ = 0.0;
    float sca = 1.0;
    [loop]
    for (int i = 0; i < 4; i++)
    {
        float h = 0.02 + 0.055 * float(i);
        float d = mapHand(pos + h * nor, false).x;
        occ += (h - d) * sca;
        sca *= 0.72;
    }
    return saturate(1.0 - 2.4 * occ);
}

float4 shadeHandRay(float2 uv)
{
    // Exact orthographic ray keeps fingertip hotspot locked 1:1 at UV (0.125, 0.125)
    // while perspective view vector V preserves rich curved Fresnel & specular across the hand
    float2 p2d = (uv - 0.5) * 2.40;
    float3 ro = float3(p2d.x, -p2d.y, 2.25);
    float3 rd = float3(0.0, 0.0, -1.0);

    float t = 1.15;
    float hitMat = 0.0;
    bool hit = false;

    [loop]
    for (int step = 0; step < 56; step++)
    {
        float3 pos = ro + rd * t;
        float2 h = mapHand(pos, true);
        if (h.x < 0.0018)
        {
            hit = true;
            hitMat = h.y;
            break;
        }
        t += h.x * 0.88;
        if (t > 3.65)
        {
            break;
        }
    }

    // Soft desktop drop shadow underneath the 3D hand (disabled slightly near edges during HCURSOR bake)
    float shadowAlpha = 0.0;
    if (!hit)
    {
        float2 shadowOff = (gBakeMode > 0.5) ? float2(-0.045, 0.055) : float2(-0.075, 0.095) * (1.0 - 0.25 * gClickAnim);
        float3 sPos = float3(p2d.x + shadowOff.x, -(p2d.y - shadowOff.y), 0.0);
        float sd = mapHand(sPos, false).x;
        float maxShadow = (gBakeMode > 0.5) ? 0.30 : 0.44;
        shadowAlpha = smoothstep(0.16, -0.04, sd) * maxShadow;
        return float4(0.0, 0.0, 0.0, shadowAlpha);
    }

    float3 pos = ro + rd * t;
    float3 N = calcHandNormal(pos);
    float3 pLocal = worldToHandLocal(pos);
    float3 V = normalize(float3(-p2d.x * 0.16, p2d.y * 0.16, 1.0));

    // Micro-surface bump & material properties
    float3 albedo;
    float roughness;
    float sssStrength;

    if (hitMat == MAT_SKIN)
    {
        // Fine skin pores & subcutaneous dorsal vein tint
        float pores = fbm3D(pLocal * 46.0) - 0.5;
        N = normalize(N + float3(pores, pores * 0.8, -pores) * 0.055);

        float veinPattern = saturate(1.0 - abs(fbm3D(pLocal * float3(14.0, 7.0, 14.0)) - 0.50) * 14.0);
        float veinMask = veinPattern * saturate(pLocal.z * 6.0) * saturate(0.32 - abs(pLocal.y));

        // Realistic slightly pallid Carmageddon flesh with warm reddish knuckles & fingertips
        float redness = saturate((pLocal.y - 0.25) * 0.65) + saturate((-0.36 - pLocal.y) * 2.2);
        float3 baseSkin = float3(0.76, 0.57, 0.47);
        float3 warmFlush = float3(0.66, 0.31, 0.27);
        albedo = lerp(baseSkin, warmFlush, saturate(redness * 0.55));
        albedo = lerp(albedo, float3(0.34, 0.33, 0.42), veinMask * 0.32);
        albedo *= (0.94 + 0.12 * fbm3D(pLocal * 18.0));

        roughness = 0.46;
        sssStrength = 0.45;
    }
    else if (hitMat == MAT_NAIL)
    {
        albedo = float3(0.84, 0.67, 0.62);
        roughness = 0.20;
        sssStrength = 0.25;
    }
    else if (hitMat == MAT_BONE)
    {
        float grain = fbm3D(pLocal * 30.0) - 0.5;
        N = normalize(N + grain * 0.04);
        albedo = lerp(float3(0.86, 0.82, 0.72), float3(0.62, 0.42, 0.34), saturate(grain + 0.35) * 0.45);
        roughness = 0.26;
        sssStrength = 0.15;
    }
    else if (hitMat == MAT_FLESH)
    {
        float fibers = fbm3D(pLocal * 34.0) - 0.5;
        N = normalize(N + fibers * 0.14);
        albedo = lerp(gBloodDeep * 0.85, gBloodBright * 0.82, saturate(fibers + 0.5));
        roughness = 0.13;
        sssStrength = 0.42;
    }
    else // MAT_BLOOD
    {
        float ripple = fbm3D(pLocal * 24.0 + gTime * 0.4) - 0.5;
        N = normalize(N + ripple * 0.05);
        albedo = lerp(gBloodDeep, gBloodBright, 0.68);
        roughness = 0.055;
        sssStrength = 0.48;
    }

    float ao = calcHandAO(pos, N);

    // Key studio light (upper-left-front) + cool rim light + warm bounce
    float3 L1 = normalize(float3(-0.52, 0.60, 0.61));
    float3 L2 = normalize(float3(0.65, -0.35, 0.67));

    float NdotL1 = dot(N, L1);
    float diff1 = saturate(NdotL1);

    // Subsurface scattering wrap glow (matches chosen blood color on wound, warm flesh on skin)
    float wrap = saturate((NdotL1 + 0.55) / 1.55);
    float sssThickness = saturate(mapHand(pos + L1 * 0.12, false).x / 0.12);
    float3 sssTint = (hitMat == MAT_BLOOD || hitMat == MAT_FLESH) ? gBloodBright : float3(0.85, 0.20, 0.11);
    float3 sssColor = sssTint * wrap * (0.42 + 0.58 * sssThickness) * sssStrength;

    // Soft raymarched key shadow check (2 fast taps)
    float sh = saturate(mapHand(pos + L1 * 0.06, false).x * 16.0)
             * saturate(mapHand(pos + L1 * 0.15, false).x * 9.0);
    sh = 0.32 + 0.68 * sh;

    float diff2 = saturate(dot(N, L2)) * 0.28;
    float3 ambient = float3(0.20, 0.18, 0.21) * ao;

    float3 color = albedo * (ambient + diff1 * sh * float3(1.04, 0.99, 0.95) + diff2 * float3(0.75, 0.80, 0.92))
                 + sssColor * ao;

    // GGX Specular
    float a = roughness * roughness;
    float a2 = a * a;
    float3 H1 = normalize(L1 + V);
    float NdotH = saturate(dot(N, H1));
    float denom = NdotH * NdotH * (a2 - 1.0) + 1.0;
    float D = a2 / max(3.14159265 * denom * denom, 1e-4);
    float NdotV = saturate(dot(N, V));
    float F = 0.04 + 0.96 * pow(1.0 - NdotV, 5.0);
    float spec = D * F * saturate(NdotL1) * sh * 0.28;

    // Secondary wet glint on gore/blood
    float3 H2 = normalize(L2 + V);
    float NdotH2 = saturate(dot(N, H2));
    float denom2 = NdotH2 * NdotH2 * (a2 * 1.5 - 1.0) + 1.0;
    float spec2 = (a2 * 1.5) / max(3.14159265 * denom2 * denom2, 1e-4) * F * saturate(dot(N, L2)) * 0.10;

    color += float3(1.0, 0.97, 0.95) * min(spec + spec2, 1.35);

    // Subtle Fresnel rim contour so the 3D hand pops cleanly over both white and dark desktop apps
    float rim = pow(1.0 - NdotV, 3.5);
    color = lerp(color, color * 0.45, rim * 0.45);

    // Gamma/tonemap polish
    color = color / (1.0 + color * 0.18);
    return float4(saturate(color), 1.0);
}

float4 PS_Hand3D(VS_QuadOut i) : SV_Target
{
    float2 texel = 1.0 / max(gHandQuadSize, float2(1.0, 1.0));
    int count = (gBakeMode > 0.5) ? 4 : 2;
    float4 acc = float4(0.0, 0.0, 0.0, 0.0);

    [loop]
    for (int s = 0; s < count; s++)
    {
        float2 off;
        if (count == 4)
        {
            if (s == 0) off = float2(-0.35, -0.15);
            else if (s == 1) off = float2( 0.15, -0.35);
            else if (s == 2) off = float2(-0.15,  0.35);
            else off = float2( 0.35,  0.15);
        }
        else
        {
            off = (s == 0) ? float2(-0.22, -0.22) : float2(0.22, 0.22);
        }
        acc += shadeHandRay(i.uv + off * texel);
    }

    return acc / float(count);
}
