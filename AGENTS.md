# render-rust: guide for AI agents

Renders GLB scenes to MP4 from the command line. Read `docs/SCENE.md` for the scene format and start from the files in `examples/`.
If `AGENTS.local.md` exists, read it too: it holds notes about this particular machine and its owner.

## Workflow

1. Look at what the models contain. Never guess names: loading a GLB prints its animations, and a wrong name lists the valid ones.
2. Write one `scene.json`.
3. Check the layout of the whole video. This takes about a second, renders nothing and answers in text:
   `render-rust scene.json check --size 1080x1920` (always pass the size of the final video)
   Fix every `PROBLEM`, or tell the user why it is intended. A `NOTE` may be fine: decide from the story. Use `"closeup": true` on a camera key when the subject is cut off on purpose.
4. Look at the whole video in one picture: `render-rust scene.json sheet sheet.png --size 1080x1920`. The check only measures positions. Whether it looks good, faces the right way and tells the story is yours to judge. Look closer at one moment with `frame 48 test.png 540 960` (a frame number, not a second) or `sheet --times 7,8.5`.
5. Judge the motion in a small draft: `render-rust scene.json video draft.mp4 --size 270x480 --quality fast`. Extract some frames in a row if you cannot watch video.
6. Render once at full size: `render-rust scene.json video out.mp4 --quality high`. Do not overwrite earlier videos.

If you cannot see images, say so, rely on step 3, and ask the user to look at the sheet and the draft.
The check also runs by itself before every `frame`, `sheet` and `video`; read its lines near the top of the log. It never stops a render.

If the MCP tools `list_assets`, `check_scene`, `preview_sheet`, `preview`, `render_video` and `render_status` are available, prefer them.
Errors start with `ERROR:` and the exit code is not 0.

## Tips

- Breakdowns: `sky: "studio"`, then `explode`, `labels`, `parts`, `section`. Test with `medium` quality, finish with `high`.
- Vertical video: `--size 1080x1920`, explode along `y`, keep the subject above the captions (y 1275), and pass the narration's word times in `captions` with `--audio voice.wav --loudness -14`.
- Walking: use `path` and leave `speed` out, so the feet do not slide.
- Blender files: `blender -b file.blend -P tools/blender_export.py -- file.glb 1024`. Give objects clear names first.
- Do not promise: true ray tracing, fluids, hair, subsurface skin, or shadows from lights without `to`.

## Changing the code

- `src/glb.rs` reads GLB and scene files. `src/caption.rs` reads word times and draws the spoken captions (`cargo test` covers the accepted formats). `src/check.rs` is the layout check; when in doubt it stays silent, so try new rules on all examples first. `src/main.rs` holds the GPU code, shaders, post-processing and video output.
- Keep existing scenes working. Render a few frames before and after a change and compare them.
- New scene fields need an English name (the serde `alias`), an entry in `docs/SCENE.md`, and one in `mcp/server.js`.

## Release rules

Every update that changes behaviour must, in the same change:

1. Raise `version` in `Cargo.toml` and in `mcp/server.js`: patch for fixes, minor for features or changed behaviour.
2. Add a dated section to `CHANGELOG.md`, in English, under Added, Changed, Fixed or Removed. Describe what the user notices.
3. Keep `README.md`, `docs/SCENE.md` and the MCP schema in step.

Never commit private or restricted files: other people's names, local paths, studio assets, and Mixamo animations. `.gitignore` already covers the known ones.
