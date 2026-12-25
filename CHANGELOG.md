# Changelog

All notable changes to render-rust. Versions follow [Semantic Versioning](https://semver.org/); before 1.0, a minor version may change behaviour.

## [0.7.0] - 2026-12-25

### Added
- Layout check. Before every `frame`, `sheet`, `range` and `video` the scene is checked for text that overlaps, does not fit or is hard to read, labels that point at hidden or off-screen parts, captions that cover the labelled part, heads and subjects that are cut off, a camera inside an object, and empty pictures. It only reports and never stops a render. `--no-check` turns it off.
- `check` runs only the check, without a graphics card.
- `sheet` puts many moments of the video into one picture, with times and marked problems. `--times 1,4.5,9` picks the moments.
- `"closeup": true` on a camera key tells the check that the subject is cut off on purpose.
- MCP: `check_scene` and `preview_sheet`. `preview` and `render_video` also return the result of the check.

### Changed
- `AGENTS.md` describes a new order of work: check, sheet, small draft for the motion, then one full render.

## [0.6.1] - 2026-12-25

### Fixed
- Caption files that hold both sentences (`beats`) and timed words (`chunks`) now use the real word times. 0.6.0 used the sentences and estimated the words.

### Changed
- A warning appears when word times had to be estimated.
- The `encoder:` line says whether the video chip or the CPU is used, and why.

## [0.6.0] - 2026-12-25

### Added
- `captions`: word-by-word captions with the spoken word highlighted, from `beats.json`, Whisper output or a list in the scene. Position, size, colours, font and words per group can be set.
- `--loudness -14` brings the soundtrack to a target loudness (measured first, then applied evenly). MCP: `loudness` in `render_video`.
- `examples/vertical-captions.json`, a 1080x1920 example.

### Changed
- Labels and chapter titles are sized for vertical videos, and automatic labels line up along the left and right edges. Landscape videos look exactly the same as before.
- In vertical videos a label's `offset` is measured in image widths instead of heights.
- The README explains what works on Linux machines without a graphics card.

### Fixed
- Videos made with the AMD video chip now carry BT.709 colour tags. Without them some players showed slightly green colours.
- The car example named two groups wrongly: the engine sits with the wheels, the exhaust and the radiator are the other group.

## [0.5.0] - 2026-12-25

### Added
- English names for every scene field and value (`objects`, `camera`, `explode`, `studio-bright`, ...). Existing Indonesian scenes render exactly the same.
- `--version` and `--help`; English option names `--size`, `--quality fast|medium|high`, `--motion-blur`.
- `docs/SCENE.md` with the full scene format, English examples, and this changelog.
- Automatic blinking also recognises `blink_left`/`blink_right` and `eyeBlinkLeft`/`eyeBlinkRight` shapes.
- MCP: the asset folder can be set with `RENDER_RUST_ASSETS` or `assets-folder.txt`.
- MIT license.

### Changed
- All messages and help texts are in English. Errors now start with `ERROR:` instead of `GAGAL:`.
- MCP tools are now called `list_assets`, `preview`, `render_video` and `render_status`. The old names still work.
- The profiling variable is now `RR_TIMING` (was `RR_WAKTU`).
- MCP output goes to `projects/` (was `proyek/`).

## [0.4.0] - 2026-12-25

### Added
- Realistic style for any GLB: ACES tone mapping, studio lighting, HDRI, clearcoat, glass, glossy floor.
- Screen-space reflections, one-bounce light, soft shadows for up to 4 spotlights.
- Motion blur by averaging several moments per frame; the number adapts to how fast things move.
- Breakdown tools: `explode`, `parts`, `labels`, `section`, `opacity`, `materials`.
- Particles: sparks, smoke, dust, rain, snow, leaves.
- Blender export script that bakes complex materials.
- `--quality`, `--gpu`, and the Intel `qsv` encoder.

### Fixed
- Machines that only offer DirectX now get a clear error instead of an empty image.

## [0.3.0] - 2026-12-25

### Added
- Smooth animation changes, upper-body layers, paths with matching footsteps, look-at, held props, riders, automatic blinking, night lamps, camera follow and background blur.
- Tool to merge Mixamo animations into one GLB.

### Changed
- About twice as fast: colour conversion on the GPU, GPU video encoding by default, depth prepass, culling, parallel loading. The car film went from 57 s to 29 s.

### Fixed
- Arms spread too wide when borrowing animations from a model with a different rest pose.

## [0.2.0] - 2026-12-25

### Added
- GLB support with skinning, morph targets, animations, normal maps and cameras.
- `scene.json`, toon style, day/evening/night skies.
- MCP server for AI agents.

## [0.1.0] - 2026-12-24

### Added
- First version: renders scenes exported from Three.js to PNG and MP4 through Vulkan.
