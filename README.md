# StickerCraftGEN

An open-source CS2 Panorama-inspired sticker craft workbench and local Vulkan VLM studio built in Rust under the **MIT License**.

![StickerCraftGEN Workbench](docs/screenshots/workbench.png)

## Features

- **Real-Time 3D WebGL Weapon & Sticker Inspector**: Renders locally extracted CS2 `.glb` weapon meshes with PBR normal/roughness/AO mapping, surface-projected decals (with per-weapon receiver bounds), and authentic wear/scrape simulation (`Paper`, `Holo`, `Foil`, `Gold`, `Glitter`, `Lenticular`).
- **Four Mode-Adaptive Craft Engines**:
  - **COLOR MATCH**: True skin hue harmony with vibrant UI theming and symmetrical motifs.
  - **CLEAN SET**: Cohesive tournament/team showcase lineups.
  - **BUDGET**: Affordable cohesive crafts avoiding ultra-expensive legacy stickers.
  - **WACKY**: Chaotic overlapping meme clusters and angled rotations.
- **Local Vulkan VLM Visual Steering (`stickercraftgen-vlm`)**: Optional local vision-language sidecar (`Qwen2.5-VL` GGUF via `llama.cpp` Vulkan) that inspects offscreen renders and refines sticker placement.
- **Steam Inventory Lock & CLI Mode**: Fetch public Steam CS2 inventories or import `.csv` / trade-up `.txt` files, filter/toggle individual items in a 5-column icon grid, lock crafting & dropdowns strictly to owned items (or craft on Vanilla/Default guns for sticker-only inventories), and run headless crafts from `stickercraftgen-cli`.
- **CS2 Map Backdrops & `!gen` / `!g` Export**: Inspect over locally extracted CS2 map dioramas (`Dust 2`, `Mirage`, `Nuke`, `Vertigo`, `Italy Sunset`) or Studio lighting, copy `!gen` / `!g` inspect codes, and save crafts to `./library/`.

## Installation & Building from Source

### Prerequisites
- Rust toolchain (`cargo`, `rustc`)
- Linux desktop WebView dependencies (`webkit2gtk-4.1`, `gtk3`) for the GUI
- Vulkan drivers (optional, for `stickercraftgen-vlm` GPU acceleration)
- A local installation of Counter-Strike 2 (auto-detected from Steam for VPK extraction of 3D models, paintkits, stickers, and map backdrops)

### Build & Run

```bash
cargo build --release --workspace
./target/release/stickercraftgen
```

Or use the included launcher:

```bash
./run.sh
```

### CLI Usage

```bash
./target/release/stickercraftgen-cli --help
```

## Controls

| Input | Action |
| :--- | :--- |
| `Left Drag` | Orbit weapon |
| `Right Drag` / `Shift + Drag` | Pan weapon |
| `Scroll` | Zoom in / out |
| `Enter` | Run craft prompt |
| `R` | Reset map camera |

## Local Assets & Legal Notice

All Counter-Strike 2 `.glb` models, textures, map dioramas, sticker PNGs, VLM `.gguf` weights, `tools/`, `library/`, and `exports/` are generated or cached **locally on your machine** from your own local Steam installation and public catalog APIs. They are excluded via `.gitignore` and are **never redistributed** in this repository.

All code in `stickercraftgen/` and `stickercraftgen-vlm/` is original clean-room implementation.

## License

MIT — see [LICENSE](LICENSE).
