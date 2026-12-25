# Changelog

All notable changes to render-rust. Versions follow [Semantic Versioning](https://semver.org/); before 1.0, a minor version may change behaviour.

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
