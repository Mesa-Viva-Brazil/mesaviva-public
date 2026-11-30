"""Blender (headless): for each dish source model, export an iPhone Quick Look USDZ
(JPEG/PNG textures, <=1024 px, ~40k triangles) and render a 24-frame turntable for phones
that cannot show 3D.

  Blender -b -P tools/blender/usdz_and_spin.py -- <src.glb|gltf> <name> <out_dir>
"""
import bpy, sys, os, math
from mathutils import Vector

argv = sys.argv[sys.argv.index("--") + 1:]
src, name, out = argv[0], argv[1], argv[2]
os.makedirs(os.path.join(out, "usdz"), exist_ok=True)
spin_dir = os.path.join(out, "spin-frames", name)
os.makedirs(spin_dir, exist_ok=True)

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=src)
meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
TRIS = int(os.environ.get("TRIS", "45000"))

# Reduce triangles for fast phone AR.
for o in meshes:
    tris = sum(len(p.vertices) - 2 for p in o.data.polygons)
    if tris > TRIS:
        m = o.modifiers.new("dec", "DECIMATE")
        m.ratio = TRIS / tris
        bpy.context.view_layer.objects.active = o
        bpy.ops.object.modifier_apply(modifier=m.name)

# Downscale textures to 1024 and keep them as JPEG/PNG (Quick Look has no WebP support).
for img in bpy.data.images:
    if img.size[0] > 1024 or img.size[1] > 1024:
        f = 1024 / max(img.size)
        img.scale(max(1, int(img.size[0] * f)), max(1, int(img.size[1] * f)))
work = os.path.join(out, "usdz", f"{name}-src")
os.makedirs(os.path.join(work, "textures"), exist_ok=True)
for i, img in enumerate(bpy.data.images):
    if img.size[0] == 0:
        continue
    if "nor" in img.name.lower() and max(img.size) > 512:  # normal maps matter less on a phone
        img.scale(512, 512)
    img.filepath_raw = os.path.join(work, "textures", f"{name}_{i}.jpg")
    img.file_format = "JPEG"
    img.save()

usdc = os.path.join(work, f"{name}.usdc")
opts = dict(filepath=usdc, selected_objects_only=False, export_materials=True, relative_paths=True,
            export_textures_mode="KEEP", generate_preview_surface=True,
            convert_orientation=True, export_global_forward_selection="NEGATIVE_Z", export_global_up_selection="Y")
bpy.ops.wm.usd_export(**opts)  # Quick Look expects Y-up, metres
print("USDC", usdc)

# Turntable: 24 frames, soft light, neutral cream background.
scene = bpy.context.scene
scene.render.engine = "BLENDER_EEVEE_NEXT" if "BLENDER_EEVEE_NEXT" in {e.identifier for e in bpy.types.RenderSettings.bl_rna.properties["engine"].enum_items} else "BLENDER_EEVEE"
scene.render.resolution_x = scene.render.resolution_y = 360
scene.render.film_transparent = False
scene.view_settings.view_transform = "Standard"
scene.view_settings.look = "None"
world = bpy.data.worlds.new("w"); scene.world = world; world.use_nodes = True
world.node_tree.nodes["Background"].inputs[0].default_value = (0.93, 0.90, 0.84, 1)
world.node_tree.nodes["Background"].inputs[1].default_value = 0.8 if float(os.environ.get("LIGHT", "1")) > 0 else 1.0

pts = [o.matrix_world @ Vector(c) for o in meshes for c in o.bound_box]
lo = Vector((min(p.x for p in pts), min(p.y for p in pts), min(p.z for p in pts)))
hi = Vector((max(p.x for p in pts), max(p.y for p in pts), max(p.z for p in pts)))
center, size = (lo + hi) / 2, (hi - lo).length

pivot = bpy.data.objects.new("pivot", None); scene.collection.objects.link(pivot); pivot.location = center
cam_data = bpy.data.cameras.new("cam"); cam_data.lens = 50
cam = bpy.data.objects.new("cam", cam_data); scene.collection.objects.link(cam); scene.camera = cam
cam.parent = pivot
dist = size * 1.4
cam.location = (0, -dist * math.cos(math.radians(35)), dist * math.sin(math.radians(35)))
track = cam.constraints.new("TRACK_TO"); track.target = pivot; track.track_axis = "TRACK_NEGATIVE_Z"; track.up_axis = "UP_Y"
LIGHT = float(os.environ.get("LIGHT", "1"))  # scans already contain real lighting: use LIGHT=0
key = bpy.data.lights.new("key", "AREA"); key.energy = 400 * size * size * LIGHT; key.size = size * 1.5
kl = bpy.data.objects.new("key", key); scene.collection.objects.link(kl); kl.location = center + Vector((size, -size, size * 1.5))
kl.constraints.new("TRACK_TO").target = pivot

for i in range(24):
    pivot.rotation_euler = (0, 0, math.radians(i * 15))
    scene.render.filepath = os.path.join(spin_dir, f"{i:02d}.png")
    bpy.ops.render.render(write_still=True)
print("SPIN", spin_dir)
