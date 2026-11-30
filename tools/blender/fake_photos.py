"""Blender (headless): photograph a dish model from 48 angles on a textured table, the way a
waiter would with a phone, to test the Object Capture pipeline end to end.

  Blender -b -P tools/blender/fake_photos.py -- <model.gltf> <out_dir>
"""
import bpy, sys, os, math, random
from mathutils import Vector

src, out = sys.argv[sys.argv.index("--") + 1:][:2]
os.makedirs(out, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=src)
meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
pts = [o.matrix_world @ Vector(c) for o in meshes for c in o.bound_box]
lo = Vector((min(p.x for p in pts), min(p.y for p in pts), min(p.z for p in pts)))
hi = Vector((max(p.x for p in pts), max(p.y for p in pts), max(p.z for p in pts)))
center, size = (lo + hi) / 2, (hi - lo).length

# Textured linen-like table so photos have features to match.
bpy.ops.mesh.primitive_plane_add(size=size * 6, location=(center.x, center.y, lo.z - 0.001))
plane = bpy.context.object
mat = bpy.data.materials.new("table"); mat.use_nodes = True
nt = mat.node_tree; bsdf = nt.nodes["Principled BSDF"]
noise = nt.nodes.new("ShaderNodeTexNoise"); noise.inputs["Scale"].default_value = 60; noise.inputs["Detail"].default_value = 8
ramp = nt.nodes.new("ShaderNodeValToRGB")
ramp.color_ramp.elements[0].color = (0.55, 0.50, 0.42, 1); ramp.color_ramp.elements[1].color = (0.93, 0.90, 0.84, 1)
nt.links.new(noise.outputs["Fac"], ramp.inputs["Fac"]); nt.links.new(ramp.outputs["Color"], bsdf.inputs["Base Color"])
plane.data.materials.append(mat)

scene = bpy.context.scene
scene.render.engine = "BLENDER_EEVEE_NEXT" if "BLENDER_EEVEE_NEXT" in {e.identifier for e in bpy.types.RenderSettings.bl_rna.properties["engine"].enum_items} else "BLENDER_EEVEE"
scene.render.resolution_x, scene.render.resolution_y = 1440, 1080
scene.render.image_settings.file_format = "JPEG"; scene.render.image_settings.quality = 92
scene.view_settings.view_transform = "Standard"
world = bpy.data.worlds.new("w"); scene.world = world; world.use_nodes = True
world.node_tree.nodes["Background"].inputs[1].default_value = 0.9
sun = bpy.data.lights.new("sun", "SUN"); sun.energy = 3.0
so = bpy.data.objects.new("sun", sun); scene.collection.objects.link(so); so.rotation_euler = (math.radians(40), 0, math.radians(30))

cam_data = bpy.data.cameras.new("cam"); cam_data.lens = 26  # phone main camera, 35mm-equivalent ~26 mm
cam = bpy.data.objects.new("cam", cam_data); scene.collection.objects.link(cam); scene.camera = cam
target = bpy.data.objects.new("t", None); scene.collection.objects.link(target); target.location = center
tc = cam.constraints.new("TRACK_TO"); tc.target = target; tc.track_axis = "TRACK_NEGATIVE_Z"; tc.up_axis = "UP_Y"

random.seed(3)
n = 0
for elev, count in ((22, 24), (50, 24)):
    for i in range(count):
        az = math.radians(i * 360 / count + random.uniform(-4, 4))
        dist = size * random.uniform(1.15, 1.35)
        e = math.radians(elev + random.uniform(-4, 4))
        cam.location = center + Vector((dist * math.cos(e) * math.cos(az), dist * math.cos(e) * math.sin(az), dist * math.sin(e)))
        scene.render.filepath = os.path.join(out, f"IMG_{n:04d}.jpg")
        bpy.ops.render.render(write_still=True)
        n += 1
print("PHOTOS", n, out)
