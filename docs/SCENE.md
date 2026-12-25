# Scene format

A scene is one JSON file. Paths are relative to that file and use `/`. Unknown fields are rejected, and wrong names produce an error that lists the valid ones.

Axes: **x** right, **y** up, **z** towards the viewer. Times are in seconds, angles in degrees, colours look like `"#ffd9a0"`.
A *key list* such as `[[1, 0], [4, 1]]` means "value 0 at second 1, value 1 at second 4", with smooth motion in between.

Wherever a part or material name is expected, a trailing `*` matches many: `"Bolt*"`. Part names are the object names from your 3D program.

The original Indonesian field names (`benda`, `kamera`, `urai`, ...) are still accepted.

## Top level

| Field | Meaning |
|---|---|
| `fps`, `duration` | default 24 fps; without `duration`, as long as the longest animation |
| `sky` | `day`, `evening`, `night`, `studio`, `studio-bright` |
| `style` | `toon` (default) or `realistic`. A studio sky or an `hdri` is always realistic |
| `objects` | the models, see below |
| `camera` | key list of camera positions |
| `lights` | extra lights; in a studio they replace the default ones |
| `labels` | captions with leader lines |
| `captions` | spoken captions, word by word, see below |
| `section` | cutaway |
| `particles` | sparks, smoke, dust, rain, snow, leaves |
| `materials` | change materials by name |
| `floor` | `true`, `false`, or `{"y", "color", "roughness", "gloss"}`; on by default in a studio |
| `background` | one colour |
| `exposure` | brightness multiplier for the realistic style |
| `hdri`, `hdri_rotate`, `hdri_strength` | light the scene with a 360 degree `.hdr` photo |
| `motion_blur` | 0 off, 0.5 like a film camera (default in the realistic style) |
| `text` | chapter titles: `{"captions": [["01", "Title", start, end]], "fade": true}`, shown with `--post` |

## Objects

| Field | Meaning |
|---|---|
| `file` | the GLB |
| `name` | needed when something else refers to this object |
| `pos`, `rotate`, `scale` | `rotate` 0 faces the viewer, 90 faces right |
| `visible` | `[appear, disappear]` |
| `opacity` | key list, 1 solid to 0 gone |
| `glow` | materials that emit light: `{"Lamp": 2}` |
| `attach` | `{"to": "Anna", "bone": "RightHand", "pos": [0, 0.05, 0.03], "rotate": [0, 0, 0], "start": 2, "end": 5}`. Without `bone` it rides on the object itself |

### Characters

| Field | Meaning |
|---|---|
| `animation` | a name, or steps `[{"t": 0, "animation": "Idle"}, {"t": 2, "animation": "Wave"}]`. Step fields: `from`, `speed`, `offset`, `once` |
| `animation_from` | borrow animations from another GLB with the same Mixamo-style bone names |
| `upper_animation` | same as `animation`, from the waist up only. `"animation": ""` releases it |
| `idle_animation` | used automatically when stopping on a path |
| `transition` | blend time, default 0.3 |
| `path` | `[[seconds, x, z], ...]` or `[seconds, x, z, y]`. Corners, starts and stops are smoothed. Repeat a point to wait there |
| `speed` | leave it out while walking: the steps then match the walking speed and the feet do not slide |
| `walk_speed` | straight walking without a path, units per second |
| `facing` | key list of angles while not walking |
| `look_at` | `[[seconds, "object" or "camera" or ""], ...]` |
| `head_turn` | `[[seconds, right-left, up-down], ...]` |
| `face` | `[[seconds, {"smile": 0.7}], ...]`. Each key replaces the previous one |
| `blink` | automatic for models with `blink_left` and `blink_right` shapes (also `eyeBlinkLeft`/`eyeBlinkRight` and `kedip_kiri`/`kedip_kanan`), default `true` |

`"once": true` plays an animation a single time and holds its last pose. The next step continues from there, which is how sitting down and standing up should be done.

### Breakdowns

```json
"explode": {
  "direction": "x", "distance": 1, "stagger": 1.2,
  "keys": [[1, 0], [4, 1], [8, 1], [11, 0]],
  "groups": [["Housing", "Fin*"], ["Stator", "Coil*"], ["Rotor", "Shaft"]],
  "fixed": []
}
```

- `direction`: `outward` moves parts away from the centre. `x`, `y`, `z` line them up on that axis without overlap; `y` stacks upwards from the floor.
- `groups` move together. If every part is listed, their order is the line-up order.
- `stagger` lets parts move one after another.

```json
"parts": {
  "Rotor":   { "spin": [2, 0, 0], "glow": [[4, 0], [5, 0.6]], "glow_color": "#ff8030" },
  "Cover*":  { "opacity": [[12, 1], [13, 0.2]] },
  "Lid":     { "move": [[1, 0, 0, 0], [2, 0, 0.5, 0]], "rotate": [[1, 0, 0, 0], [2, 90, 0, 0]], "pivot": "Hinge", "visible": [0, 9] }
}
```

`spin` is in turns per second. `move` and `rotate` keys are `[seconds, x, y, z]`.

## Camera

`[{"t": 0, "from": [x, y, z], "to": [x, y, z], "fov": 30, "follow": "Anna", "blur": 2}]`

- Two keys with the same `t` make a hard cut.
- `follow` makes `from` and `to` relative to that object.
- `blur`: 0 sharp, 2 medium, 4 strong. The focus distance is the distance to `to`.
- `"closeup": true`: the subject is cut off on purpose around this key. It changes nothing in the picture; the layout check just stays quiet about it.
- Without a camera, the first camera inside a GLB is used, or an automatic view.

## Lights

`[{"pos": [x, y, z], "to": [x, y, z], "color": "#ffd49a", "intensity": 5, "angle": 35, "softness": 0.12, "shadow": true, "dim": [[4, 0], [5, 1]], "attach": {...}}]`

With `to` it is a spotlight and casts a shadow (at most 4 of them). Without `to` it shines in all directions without a shadow.

## Labels

`[{"part": "Rotor", "text": "ROTOR", "sub": "the part that spins", "start": 4, "end": 8, "offset": [0.2, -0.2]}]`

`part` is a part, an object, or `"object/part"`. `offset` is measured in lengths of the shorter image side; negative y is up.

In vertical videos the text is a little larger, and labels without an `offset` line up along the left and right edges.

## Captions

`{"file": "beats.json", "y": 1275, "size": 100, "color": "#ffffff", "highlight": "#facc15", "max_words": 4, "uppercase": true}`

Shows the narration in short groups and highlights the word being spoken. Always drawn, also without `--post`. Only `file` or `words` is required.

| Field | Meaning |
|---|---|
| `file` | JSON file with word times, relative to the scene file |
| `words` | the same data directly in the scene: `[["HELLO", 0.2, 0.5], ...]` |
| `y` | centre of the text. `y` and `size` are pixels of a 1080x1920 frame and scale with other sizes. Default: 1275 in vertical videos, near the bottom otherwise |
| `size` | default 100. A group with a very long word shrinks to fit |
| `max_words` | words per group, default 4. A group also ends at the end of a sentence and at pauses |
| `offset` | shift all words in seconds |
| `font` | path to another TTF or OTF font |

Accepted files: Whisper and WhisperX output, `{"segments": [...]}`, `{"beats": [...]}` or a plain list, where every entry has a `word` or `text` with `start` and `end` (or `duration`) in seconds, or `start_ms` and `end_ms`. Entries that hold a whole sentence without word times are divided by word length, which is only approximate (a warning says so). If a file holds both sentences and words, the word times are used.

## Section

`{"direction": [0, 0, 1], "point": [0, 0, 0], "objects": [], "except": ["Rotor"], "color": "#d2452e", "keys": [[1, 0.5], [3, 0]]}`

Everything on the `direction` side of the plane is removed. `keys` slide the plane. Works best on closed meshes.

## Particles

`[{"type": "sparks", "pos": [x, y, z], "attach": {...}, "start": 2, "end": 4}]`

Optional: `rate`, `direction`, `speed`, `spread`, `life`, `size`, `color`, and `area` for rain, snow and leaves.

## Materials

`{"Paint*": {"color": "#c01818", "roughness": 0.3, "metallic": 0, "clearcoat": 1, "transmission": 0, "emission": 0}}`
