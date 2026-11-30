"""Blender (headless): Object Capture USDZ -> menu-ready GLB at true size, plus a check render.
Photos from phones without LiDAR have no real scale, so the dish is scaled to its measured width.

  Blender -b -P tools/blender/capture_to_glb.py -- <capture.usdz> <width_cm> <out.glb> [check.png]
"""
import bpy, sys, math
from mathutils import Vector

a = sys.argv[sys.argv.index("--") + 1:]
src, width_cm, out = a[0], float(a[1]), a[2]
check = a[3] if len(a) > 3 else None
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.wm.usd_import(filepath=src)
meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
for o in meshes:
    o.select_set(True)
bpy.context.view_layer.objects.active = meshes[0]
if len(meshes) > 1:
    bpy.ops.object.join()
obj = bpy.context.view_layer.objects.active
bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)

# Scale to the measured width and put the dish on the table (z = 0), centred.
pts = [obj.matrix_world @ v.co for v in obj.data.vertices]
lo = Vector((min(p.x for p in pts), min(p.y for p in pts), min(p.z for p in pts)))
hi = Vector((max(p.x for p in pts), max(p.y for p in pts), max(p.z for p in pts)))
w = max(hi.x - lo.x, hi.y - lo.y)
s = (width_cm / 100.0) / w
obj.scale = (s, s, s)
bpy.ops.object.transform_apply(scale=True)
pts = [obj.matrix_world @ v.co for v in obj.data.vertices]
lo = Vector((min(p.x for p in pts), min(p.y for p in pts), min(p.z for p in pts)))
hi = Vector((max(p.x for p in pts), max(p.y for p in pts), max(p.z for p in pts)))
obj.location -= Vector(((lo.x + hi.x) / 2, (lo.y + hi.y) / 2, lo.z))
bpy.ops.object.transform_apply(location=True)
print("SIZE_CM", round((hi.x - lo.x) * 100, 1), round((hi.y - lo.y) * 100, 1), round((hi.z - lo.z) * 100, 1),
      "TRIS", sum(len(p.vertices) - 2 for p in obj.data.polygons))

bpy.ops.export_scene.gltf(filepath=out, export_format="GLB", export_draco_mesh_compression_enable=True,
                          export_image_format="WEBP", export_apply=True)
print("GLB", out)

if check:
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_EEVEE_NEXT" if "BLENDER_EEVEE_NEXT" in {e.identifier for e in bpy.types.RenderSettings.bl_rna.properties["engine"].enum_items} else "BLENDER_EEVEE"
    scene.render.resolution_x = scene.render.resolution_y = 480
    scene.view_settings.view_transform = "Standard"
    world = bpy.data.worlds.new("w"); scene.world = world; world.use_nodes = True
    world.node_tree.nodes["Background"].inputs[0].default_value = (0.93, 0.90, 0.84, 1)
    size = width_cm / 100.0
    cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam")); scene.collection.objects.link(cam); scene.camera = cam
    cam.location = (0, -size * 1.4, size * 1.0)
    t = bpy.data.objects.new("t", None); scene.collection.objects.link(t); t.location = (0, 0, size * 0.15)
    c = cam.constraints.new("TRACK_TO"); c.target = t; c.track_axis = "TRACK_NEGATIVE_Z"; c.up_axis = "UP_Y"
    sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN")); scene.collection.objects.link(sun)
    sun.data.energy = 3; sun.rotation_euler = (math.radians(40), 0, math.radians(30))
    scene.render.filepath = check
    bpy.ops.render.render(write_still=True)
    print("CHECK", check)
