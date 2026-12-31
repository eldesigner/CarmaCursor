# CarmaCursor 3D (Direct3D 11 + HLSL)

A native Windows utility written in Rust that recreates the iconic **Carmageddon** severed bloody hand cursor as a **real-time sculpted 3D model** with **HLSL shader fluid blood** powered by **Direct3D 11 + DirectComposition**.

---

## English

### Features
- **Procedural 3D severed hand (HLSL raymarching + PBR + SSS):**
  - Sculpted anatomical hand: phalanges, extensor tendons, joint creases, subcutaneous veins, keratin fingernail, jagged wrist cut, protruding radius & ulna bones with marrow cavities, and a pulsing blood clot.
  - Subsurface scattering, 3D ambient occlusion, soft self-shadowing, and a projected drop shadow over desktop windows.
  - **Live 3D physics:** tilts and rolls with mouse inertia pivoted around the pointing index fingertip (hotspot stays locked 1:1), flexes downward on click, and oozes blood from the swinging wrist stump.
  - **Seamless hardware cursor fallback:** automatically hides all 13 standard system cursors during live 3D mode (so browser link/text cursors never overlap) and switches to a GPU-baked 3D `HCURSOR` over Start Menu, Taskbar, popup menus, and elevated Admin windows (UIPI).
- **2-pass HLSL fluid blood on screen:**
  - Metaball liquid heightfield (`R16G16B16A16_FLOAT`) where droplets, directional splatters, and rivulets merge via surface tension.
  - Vivid translucent edges, 3D meniscus normals, GGX glossy highlights, and soft contact shadows.
  - Viscous slip-stick dripping with capillary meander and beaded trails.
- **System tray settings (`EN / RU`):**
  - Automatic OS language detection + manual switch in `Language / Язык`.
  - Blood color presets: `Bright scarlet`, `Scarlet`, `Crimson`, `Dark venous`, `Zombie green (1997)`.
  - Intensity (`Low` / `Medium` / `High`), droplet size, 3D hand size (`96×96` / `128×128` / `160×160`), fullscreen auto-pause, `Wipe blood off screen`.
  - Optional custom cursor override via `custom/cursor.cur` or `custom/cursor.png`.
  - Guaranteed system cursor restoration on exit, crash, session end, or `Ctrl+C`.

### Build
```powershell
cargo test
cargo build --release
```
Output binary: `target\release\carma_cursor.exe`.

---

## Русский

Нативная Windows-утилита на Rust, воссоздающая культовый курсор из **Carmageddon** в виде реалистичной **3D-модели отрубленной руки** с **шейдерной жидкой кровью** на базе **Direct3D 11 + DirectComposition**.

### Возможности
- **Процедурная 3D-модель отрубленной руки (HLSL Raymarching + PBR + SSS):**
  - Анатомическая скульптура кисти: фаланги, сухожилия, складки суставов, подкожные вены, ноготь, рваный срез запястья, две сколотые кости предплечья (лучевая и локтевая) и пульсирующий сгусток крови.
  - Подповерхностное рассеивание света (SSS), 3D Ambient Occlusion, мягкие собственные тени и проекционная тень на рабочий стол.
  - **Живая 3D-физика:** наклон и крен по инерции вокруг кончика указательного пальца (точка клика всегда точна), нажатие пальца и сжатие культи при клике.
  - **Умный аппаратный курсор:** скрывает все 13 системных курсоров (чтобы курсоры ссылок/текста в браузере не лезли поверх) и автоматически переключается на запечённый 3D-`HCURSOR` над меню «Пуск», панелью задач, контекстными меню и окнами администратора.
- **Шейдерная жидкая кровь (2-проходный HLSL):**
  - Метабольное поле высоты (`R16G16B16A16_FLOAT`), 3D-нормали мениска, GGX-блики, контактная тень и вязкое slip-stick стекание.
- **Меню в системном трее (`EN / RU`):**
  - Автоопределение языка Windows + ручной выбор в `Language / Язык`.
  - Цвет крови (`Ярко-алая`, `Алая`, `Рубиновая`, `Тёмная венозная`, `Зелёная (зомби 1997)`), интенсивность, размер капель и руки (`96×96` / `128×128` / `160×160`), автопауза в полноэкранных играх, `Смыть кровь с экрана`.
  - Поддержка своего `custom/cursor.cur` или `custom/cursor.png`.
  - Гарантированное восстановление системных курсоров при выходе, сбое или завершении сеанса.

### Сборка
```powershell
cargo test
cargo build --release
```
Готовый файл: `target\release\carma_cursor.exe`.

---

## Author / Автор
**Max Tanygin** (umax.designer@gmail.com)

## License / Лицензия
[MIT License](LICENSE) © 2026 Max Tanygin
