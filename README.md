# render-rust

A fast offscreen GPU renderer that turns **GLB models + one small JSON file into MP4 video**.
Built for two jobs: 3D cartoons, and realistic exploded-view breakdowns of machines and products.
One executable, no window, no editor. You, or an AI agent, only write the scene.

![Exploded car](docs/exploded-car.jpg)

| | |
|---|---|
| ![Assembled](docs/car.jpg) | ![Cutaway](docs/cutaway.jpg) |
| ![X-ray](docs/x-ray.jpg) | ![Exploded motor](docs/exploded-motor.jpg) |

<img src="docs/vertical-captions.jpg" alt="Vertical video with word-by-word captions" width="300">

One `sheet` shows the whole video before it is rendered:

![Contact sheet](docs/sheet.jpg)

See [CHANGELOG.md](CHANGELOG.md) for what changed in each version.

## Speed

Full HD to finished MP4 on an RX 580 and a Ryzen 3 3200G:

| Scene | Time |
|---|---|
| Toon village scene, 4 characters, about 900k triangles | about 85 fps |
| Realistic car breakdown with motion blur, 14 s of video | 18 s at `medium`, 53 s at `high` |

For comparison, Blender Eevee (48 samples) needed about 1.8 s per frame for the same toon scene on the same PC.

## Features

- **Toon style**: skinning, face expressions, animation blending, animation retargeting between Mixamo-style rigs, walking along paths without foot sliding, look-at, held props, automatic blinking.
- **Realistic style**: PBR metal, paint and glass, studio lighting or HDRI, glossy floor, screen-space reflections and bounce light, soft shadows from up to 4 spotlights, motion blur, depth of field.
- **Breakdowns**: automatic explode and reassemble, labels with leader lines, cutaways, x-ray view, highlighted or spinning parts, material overrides.
- **Vertical video**: word-by-word captions from Whisper or `beats.json`, the spoken word highlighted, and a soundtrack brought to -14 LUFS.
- **Particles**: sparks, smoke, dust, rain, snow, leaves.
- **Layout check**: before every render the whole video is checked in about a second for overlapping or unreadable text, labels that point at hidden or off-screen parts, and subjects or heads that are cut off. Deliberate close-ups are left alone.
- **Contact sheet**: many moments of the video in one picture, problem moments marked.
- **AI friendly**: an MCP server, strict JSON checking, and error messages that list the valid names.

## Install

1. Download the zip from the Releases page and unpack it, or build it yourself (below).
2. Install [ffmpeg](https://ffmpeg.org/) and make sure it is on `PATH`.
3. A graphics card with a Vulkan driver is required. AMD is tested. NVIDIA and Intel should work but have not been tested.

## Use

```sh
render-rust examples/breakdown-car.json video car.mp4 --quality high
render-rust examples/breakdown-car.json frame 240 test.png 960 540     # one test image
render-rust examples/vertical-captions.json video short.mp4 --size 1080x1920   # add: --audio voice.wav --loudness -14
render-rust model.glb video model.mp4                                  # a GLB on its own
render-rust examples/breakdown-car.json check                          # find layout problems without rendering
render-rust examples/breakdown-car.json sheet sheet.png                # 12 moments in one picture
render-rust --help
```

A minimal breakdown:

```json
{
  "duration": 10,
  "sky": "studio",
  "objects": [{
    "file": "motor.glb",
    "explode": { "direction": "x", "stagger": 1.2, "keys": [[1, 0], [4, 1], [7, 1], [9.5, 0]] }
  }],
  "labels": [{ "part": "Rotor", "text": "ROTOR", "sub": "the part that spins", "start": 4, "end": 7 }],
  "camera": [{ "t": 0, "from": [1.6, 2.1, 6.4], "to": [0, 0.5, 0], "fov": 32 }]
}
```

Every field is described in [docs/SCENE.md](docs/SCENE.md).

### From Blender

```sh
blender -b machine.blend -P tools/blender_export.py -- machine.glb 1024
```

Procedural materials are baked to textures automatically and the `.blend` file is not modified. Object names become part names.

### With an AI agent

- **Claude Desktop**: open `mcp/render-rust.mcpb`.
- **Other MCP clients**: copy `mcp/config-example.json` into the client's settings and fix the paths. Needs Node.js 18 or newer.
- **Agents with a shell**: point them at [AGENTS.md](AGENTS.md).

## Limits

- Reflections and bounce light are computed from what is on screen, not ray traced. Glass refraction is an approximation.
- No subsurface skin, hair, fluids, or volumetric smoke.
- At most 16 active lights. Shadows come from the sun and up to 4 spotlights.
- Windows needs a graphics card with a Vulkan driver.
- Linux without a graphics card (for example a VPS) works through Mesa's software driver (`apt install mesa-vulkan-drivers`), but it is slow: about 3.5 s per 1080x1920 frame on 2 cores, so a 15 s video at 30 fps takes close to half an hour. There is no ready-made Linux download; build it with cargo.

## Build

```sh
cargo build --release
```

`build.bat` does the same on Windows and copies the executable next to itself.
Source comments and many internal names are still in Indonesian; the interface, the messages and the docs are in English.

## License

MIT, see [LICENSE](LICENSE). Third-party parts keep their own licenses:

- Barlow Condensed font, SIL Open Font License, see `assets/OFL.txt`.
- Mixamo animations are not included because their raw files may not be redistributed. Download your own and merge them with `tools/merge_mixamo.py`.
