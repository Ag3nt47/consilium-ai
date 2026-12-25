"""A test scene for the Blender adapter: a red cube on a plane, exported as glTF and rendered once.

Meant to be run by Blender itself:
    blender --background --python-exit-code 1 --python blender-scene.py
It writes harness_cube.glb and harness_cube.png beside this file.
"""
import os

import bpy

out = os.path.dirname(os.path.abspath(__file__))

# Start from an empty scene, so the result does not depend on the person's startup file.
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene

bpy.ops.mesh.primitive_cube_add(size=2, location=(0, 0, 1))
cube = bpy.context.active_object
cube.name = "HarnessCube"
material = bpy.data.materials.new("HarnessRed")
material.diffuse_color = (0.8, 0.1, 0.1, 1.0)
# Renders read the material's nodes, not the viewport colour above.
if material.node_tree is None:
    material.use_nodes = True
shader = material.node_tree.nodes.get("Principled BSDF")
if shader is not None:
    shader.inputs["Base Color"].default_value = (0.8, 0.1, 0.1, 1.0)
cube.data.materials.append(material)
bpy.ops.mesh.primitive_plane_add(size=10)

bpy.ops.object.light_add(type="SUN", location=(4, -4, 8))
bpy.context.active_object.data.energy = 3.0
bpy.ops.object.camera_add(location=(6, -6, 5))
camera = bpy.context.active_object
camera.rotation_euler = (cube.location - camera.location).to_track_quat("-Z", "Y").to_euler()
scene.camera = camera

glb = os.path.join(out, "harness_cube.glb")
bpy.ops.export_scene.gltf(filepath=glb, export_format="GLB")

# Cycles on the processor needs no graphics card and no display, so it also runs with no window.
scene.render.engine = "CYCLES"
scene.cycles.device = "CPU"
scene.cycles.samples = 16
scene.render.resolution_x = 320
scene.render.resolution_y = 240
scene.render.resolution_percentage = 100
scene.render.image_settings.file_format = "PNG"
png = os.path.join(out, "harness_cube.png")
scene.render.filepath = png
bpy.ops.render.render(write_still=True)

for path in (glb, png):
    print("wrote", path, os.path.getsize(path), "bytes")
print("objects:", sorted(obj.name for obj in scene.objects))
