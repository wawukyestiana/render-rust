# Merge every Mixamo FBX in a folder into one GLB holding the skeleton and all animations (no mesh).
# Mixamo files may not be redistributed, so this repository ships without them.
# blender -b -P merge_mixamo.py -- "fbx folder" "output.glb"
import bpy, sys, os, glob
a = sys.argv[sys.argv.index("--") + 1:]
folder, out = a[0], os.path.abspath(a[1])
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.fps = 30
main, rest = None, None
for p in sorted(glob.glob(os.path.join(folder, "*.fbx"))):
    name = os.path.splitext(os.path.basename(p))[0]
    name = name.split("_", 1)[1] if "_" in name else name  # drop the character prefix
    old = set(bpy.data.objects)
    bpy.ops.import_scene.fbx(filepath=p)
    new = [o for o in bpy.data.objects if o not in old]
    arm = next(o for o in new if o.type == "ARMATURE")
    act, slot = arm.animation_data.action, arm.animation_data.action_slot
    act.name = name
    r = {b.name: b.matrix_local.copy() for b in arm.data.bones}
    if main is None:
        main, rest = arm, r
        arm.animation_data.action = None
        scale0 = arm.scale[:]
    else:
        diff = max((max(abs(x) for row in (r[n] - rest[n]) for x in row) for n in rest if n in r), default=0)
        if diff > 1e-2 or set(r) != set(rest) or any(abs(x - y) > 1e-5 for x, y in zip(arm.scale, scale0)):
            print("WARNING skeleton differs:", name, round(diff, 4), len(r), len(rest))
    tr = main.animation_data.nla_tracks.new()
    tr.name = name
    st = tr.strips.new(name, 0, act)
    st.action_slot = slot
    st.name = name
    for o in new:
        if o is not main:
            bpy.data.objects.remove(o, do_unlink=True)
for o in list(bpy.data.objects):
    if o is not main:
        bpy.data.objects.remove(o, do_unlink=True)
bpy.ops.export_scene.gltf(filepath=out, export_format="GLB", export_animation_mode="NLA_TRACKS", export_yup=True,
    export_optimize_animation_size=True, export_optimize_animation_keep_anim_armature=False, export_materials="NONE", export_anim_slide_to_zero=True)
print("done", out, os.path.getsize(out), len(main.animation_data.nla_tracks), "animations")
