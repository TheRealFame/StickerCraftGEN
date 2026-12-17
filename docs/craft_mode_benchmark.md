# CS2 Sticker Craft Mode Benchmark & Community Calibration

## 1. CS2 Sticker Craft Community Benchmarks (2024–2026 Meta)
Researched common CS2 5-slot craft conventions (CSInspect, CsSkinCrafts, CS.MONEY, Reddit/YouTube showcases):
- **Scraped Holo / Borderless Meta (`SHOWCASE` / `COLOR_MATCH`):** Modern Major capsules (Stockholm 2021, Antwerp 2022, Paris 2023, Copenhagen 2024, Shanghai 2024, Katowice 2019) strip their tournament borders cleanly at **`0.75–0.85` wear** (`15%–25%` condition), leaving crisp borderless Holo/Glitter logos along the receiver (`x ∈ [-0.62..+0.62]`).
- **5x Budget Modifier Crafts (`BUDGET`):** Cheap Paris 2023 / Antwerp 2022 / Stockholm 2021 Glitters & Papers scraped to `0.78` deliver high-shine Holo/Glitter looks without expensive Katowice 2014/2015, DreamHack 2014, Cologne 2014, or Gold/Foil stickers.
- **Wacky / Cursed / Troll Crafts (`WACKY`):** Tightly overlapping clusters (`x ∈ [-0.22..+0.22]`, `y ∈ [-0.10..+0.10]`) with exaggerated rotations (`-48°..+165°`), mixed partial scrapes (`0.00–0.32`), and meme/character/face stickers (`Bomb Doge`, `Chompers`, `Clown Nose`, `Blinky`, `Ouchie`, `Surf`, `Banana`, `Googly`).

---

## 2. Live 4-Mode VLM Steering Comparison (`AK-47 | Slate`, `stickercraftgen-vlm` Vulkan)

| Mode | Strategy & Initial Scrape | Selected Stickers (Live Run) | VLM Steering Behavior | `!gen` Output |
| :--- | :--- | :--- | :--- | :--- |
| **`COLOR_MATCH`** | Dominant skin RGB distance + tight `0.58` receiver span, `0.76` borderless scrape on Major stickers | `TeSeS (Glitter) Paris 2023`, `GuardiaN (Foil) Cologne 2015`, `mynio (Holo) Paris 2023`, `ropz (Glitter) Paris 2023`, `JT (Glitter) Paris 2023` | `slot=0 left`, `slot=2 scrape_more` ("remove dark border") | `!gen 7 1035 420 0.4000 6830 0.76 411 0.76 6891 0.85 7086 0.76 7170 0.76` |
| **`SHOWCASE` ("CLEAN SET")** | Same-Major / same-team cohesive Holo/Glitter set (`0.78` borderless scrape, `0.62` span) | 5/5 **Paris 2023** (`TeSeS`, `mynio (Holo)`, `ropz`, `JT`, `HooXi`) | `slot=0 right`, `slot=1 left`, `slot=3 scrape_more` | `!gen 7 1035 420 0.4000 6830 0.78 6891 0.78 7086 0.78 7170 0.85 6914 0.78` |
| **`BUDGET`** | Heavy `-110` penalty on Kato 2014/2015, DreamHack/Cologne 2014, Gold, Foil; `+14` on modern cheap Glitters (`0.78` scrape) | 5/5 affordable **Paris 2023** Glitters/Holo (`TeSeS`, `ropz`, `JT`, `HooXi`, `mynio`) | `slot=0 right`, `slot=0 left`, `slot=3 down` | `!gen 7 1035 420 0.4000 6830 0.78 7086 0.78 7170 0.78 6914 0.78 6891 0.78` |
| **`WACKY`** | Meme keyword scoring + tight overlapping cluster `[-0.22..+0.22]` + chaotic rotations `[-48°..+165°]` | `Bomb Doge`, `Flickshot`, `Sticker Bomb Surf Ava (Foil)`, `Fire Serpent Surf K (Foil)`, `Flick Shotter` | `slot=0 scrape_more`, `slot=2 rotate_ccw` ("Cursed head tilted to the right") | `!gen 7 1035 420 0.4000 104 0.10 273 0.18 4877 0.00 4952 0.32 5250 0.00` |

---

## 3. Tuning Applied From Benchmark
1. **Scrape Cap Guard (`0.85`):** During the `COLOR_MATCH` benchmark, the VLM triggered `scrape_more` twice on slot 2 (`0.76 -> 0.92`), which risked over-scraping the logo core. [`apply_nudge`](file:///home/fame/Downloads/StickerCraftGEN/stickercraftgen/src/crafting.rs#L86-L89) now caps `scrape_more` at `0.85` for `COLOR_MATCH`, `SHOWCASE`, and `BUDGET` (keeping `0.95` for `WACKY`).
2. **Tightened Wacky Overlap:** Pulled `WACKY` initial X/Y offsets inward (`[-0.22..+0.22]`) so meme stickers genuinely overlap into faces/clusters on the receiver.
3. **Clean-Scrape Major Bonus:** Added explicit weighting for `Stockholm 2021`, `Antwerp 2022`, `Paris 2023`, `Copenhagen 2024`, `Shanghai 2024`, and `Katowice 2019` in `SHOWCASE` and `BUDGET` so borderless `0.78` scrapes produce authentic modern CS2 crafts.
