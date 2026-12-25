# Export a Blender scene to GLB for render-rust. Complex materials (noise, bump, mixed nodes) are baked to images.
# blender -b machine.blend -P blender_export.py -- machine.glb [texture size, default 1024]
# The .blend file itself is never modified.
import bpy, sys, os
import numpy as np

args = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
out = os.path.abspath(args[0]) if args else os.path.splitext(bpy.data.filepath)[0] + ".glb"
SIZE = int(args[1]) if len(args) > 1 else 1024
S = bpy.context.scene

def principled(m):
    if not m or not m.node_tree:
        return None, None
    o = next((n for n in m.node_tree.nodes if n.type == "OUTPUT_MATERIAL" and n.is_active_output), None)
    if not o or not o.inputs[0].links:
        return None, o
    n = o.inputs[0].links[0].from_node
    return (n if n.type == "BSDF_PRINCIPLED" else None), o

def simple(m):
    if not m or not m.node_tree:
        return True
    p, o = principled(m)
    if o is None or not o.inputs[0].links:
        return True
    if p is None:
        return False
    for name in ("Base Color", "Roughness", "Metallic", "Emission Color", "Normal", "Alpha"):
        i = p.inputs.get(name)
        if not i or not i.links:
            continue
        n = i.links[0].from_node
        if name == "Normal":
            if n.type != "NORMAL_MAP" or not n.inputs["Color"].links or n.inputs["Color"].links[0].from_node.type != "TEX_IMAGE":
                return False
            continue
        if n.type == "TEX_IMAGE" or (n.type == "SEPARATE_COLOR" and n.inputs[0].links and n.inputs[0].links[0].from_node.type == "TEX_IMAGE"):
            q = n if n.type == "TEX_IMAGE" else n.inputs[0].links[0].from_node
            if not q.inputs["Vector"].links or q.inputs["Vector"].links[0].from_node.type in {"UVMAP", "TEX_COORD"}:
                continue
        return False
    return True

def deformed(o):  # is this mesh driven by bones or shape keys
    return bool(o.data.shape_keys) or any(m.type == "ARMATURE" for m in o.modifiers)

S.render.engine = "CYCLES"
S.cycles.samples = 1
S.render.bake.margin = 6
S.render.bake.use_selected_to_active = False
dg = bpy.context.evaluated_depsgraph_get()
complex_objects = [o for o in S.objects if o.type == "MESH" and any(not simple(s.material) for s in o.material_slots)]
print("meshes with complex materials:", len(complex_objects), [o.name for o in complex_objects][:20])
done = {}
for o in complex_objects:
    key = (o.data.name, tuple(s.material.name if s.material else "" for s in o.material_slots)) if not o.modifiers else o.name
    if key in done:
        o.data = done[key]
        continue
    if not deformed(o) and o.modifiers:
        o.data = bpy.data.meshes.new_from_object(o.evaluated_get(dg), preserve_all_data_layers=True, depsgraph=dg)
        o.modifiers.clear()
    elif o.data.users > 1:
        o.data = o.data.copy()
    bpy.ops.object.select_all(action="DESELECT")
    o.hide_render = False
    o.hide_set(False)
    o.select_set(True)
    bpy.context.view_layer.objects.active = o
    uv = o.data.uv_layers.new(name="bake")
    if uv is None:
        print("SKIPPED", o.name, "because all UV layers are in use")
        continue
    o.data.uv_layers.active = uv
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(angle_limit=1.15, island_margin=0.01)
    bpy.ops.object.mode_set(mode="OBJECT")
    for s in o.material_slots:  # own copy, so other objects keep their material
        s.material = s.material.copy() if s.material else bpy.data.materials.new("plain")
        if not s.material.node_tree:
            s.material.use_nodes = True

    def image(name, is_color):
        im = bpy.data.images.new(f"{o.name}_{name}", SIZE, SIZE)
        im.colorspace_settings.name = "sRGB" if is_color else "Non-Color"
        for s in o.material_slots:
            t = s.material.node_tree
            n = t.nodes.get("__bake") or t.nodes.new("ShaderNodeTexImage")
            n.name = "__bake"
            n.image = im
            t.nodes.active = n
        return im

    def bake_input(name, socket, is_color):  # bake one material input through emission
        im = image(name, is_color)
        undo = []
        for s in o.material_slots:
            t = s.material.node_tree
            p, ko = principled(s.material)
            if ko is None:
                continue
            source = ko.inputs[0].links[0].from_socket if ko.inputs[0].links else None
            e = t.nodes.new("ShaderNodeEmission")
            if p:
                i = p.inputs[socket]
                if i.links:
                    t.links.new(i.links[0].from_socket, e.inputs[0])
                else:
                    v = i.default_value
                    e.inputs[0].default_value = tuple(v) if hasattr(v, "__len__") else (v, v, v, 1)
            else:
                e.inputs[0].default_value = (0.5, 0.5, 0.5, 1) if socket == "Roughness" else (0, 0, 0, 1)
            t.links.new(e.outputs[0], ko.inputs[0])
            undo.append((t, e, ko, source))
        bpy.ops.object.bake(type="EMIT")
        for t, e, ko, source in undo:
            t.nodes.remove(e)
            if source:
                t.links.new(source, ko.inputs[0])
        return im

    print("baking", o.name)
    all_principled = all(principled(s.material)[0] for s in o.material_slots)
    if all_principled:
        color = bake_input("color", "Base Color", True)
    else:  # mixed shaders: use their diffuse colour
        color = image("color", True)
        bpy.ops.object.bake(type="DIFFUSE", pass_filter={"COLOR"})
    rough, metal = bake_input("roughness", "Roughness", False), bake_input("metallic", "Metallic", False)
    a, b = (np.empty(SIZE * SIZE * 4, np.float32) for _ in range(2))
    rough.pixels.foreach_get(a)
    metal.pixels.foreach_get(b)
    a[2::4] = b[0::4]
    a[0::4] = 1
    orm = bpy.data.images.new(f"{o.name}_roughness_metallic", SIZE, SIZE)
    orm.colorspace_settings.name = "Non-Color"
    orm.pixels.foreach_set(a)
    orm.update()
    normal = None
    if any((principled(s.material)[0] or {"inputs": {}}) and principled(s.material)[0] and principled(s.material)[0].inputs["Normal"].links for s in o.material_slots):
        normal = image("normal", False)
        S.cycles.samples = 8
        bpy.ops.object.bake(type="NORMAL", normal_space="TANGENT")
        S.cycles.samples = 1
    M = bpy.data.materials.new(o.material_slots[0].material.name.split(".")[0] + " " + o.name)
    M.use_nodes = True
    t = M.node_tree
    p = t.nodes["Principled BSDF"]
    def texture(im):
        n = t.nodes.new("ShaderNodeTexImage")
        n.image = im
        return n
    t.links.new(texture(color).outputs[0], p.inputs["Base Color"])
    sp = t.nodes.new("ShaderNodeSeparateColor")
    t.links.new(texture(orm).outputs[0], sp.inputs[0])
    t.links.new(sp.outputs[1], p.inputs["Roughness"])
    t.links.new(sp.outputs[2], p.inputs["Metallic"])
    if normal:
        nm = t.nodes.new("ShaderNodeNormalMap")
        t.links.new(texture(normal).outputs[0], nm.inputs["Color"])
        t.links.new(nm.outputs[0], p.inputs["Normal"])
    old = principled(o.material_slots[0].material)[0]
    if old:  # values that are not baked
        for n in ("Coat Weight", "Coat Roughness", "Transmission Weight", "IOR", "Emission Strength", "Emission Color"):
            if n in old.inputs and not old.inputs[n].links:
                p.inputs[n].default_value = old.inputs[n].default_value
    for l in [l for l in o.data.uv_layers if l.name != "bake"]:
        o.data.uv_layers.remove(l)
    o.data.materials.clear()
    o.data.materials.append(M)
    for q in o.data.polygons:
        q.material_index = 0
    done[key] = o.data

can_apply = not any(o.type == "MESH" and o.data.shape_keys for o in S.objects)
bpy.ops.export_scene.gltf(filepath=out, export_format="GLB", export_apply=can_apply, export_cameras=True, export_yup=True, export_image_format="AUTO")
print("DONE", out, round(os.path.getsize(out) / 1e6, 1), "MB")
