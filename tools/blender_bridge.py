"""Blender bridge: drives Blender headlessly for the Ferrum engine.

Run inside Blender:

    blender -b --python tools/blender_bridge.py -- --fixture --out bridge.glb
    blender -b scene.blend --python tools/blender_bridge.py -- --out bridge.glb
    blender -b --python tools/blender_bridge.py -- --fixture --save-blend fixture.blend

The script exports the scene (or, with --fixture, a scene it builds itself:
an armature, a skinned cube and a keyframed bone rotation) as a .glb with the
animations baked, and prints BRIDGE_OK <path> or BRIDGE_FAIL <reason> so the
calling tool can tell what happened.
"""

import os
import sys

import bpy


def args_after_dash_dash():
    argv = sys.argv
    if "--" in argv:
        return argv[argv.index("--") + 1:]
    return []


def fail(reason):
    print("BRIDGE_FAIL {}".format(reason))
    sys.exit(1)


def make_fixture():
    """A two-bone armature, a cube skinned to it, and a keyed rotation."""
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.frame_start = 1
    scene.frame_end = 24

    bpy.ops.object.armature_add(enter_editmode=True, location=(0, 0, 0))
    arm = bpy.context.active_object
    bones = arm.data.edit_bones
    root = bones[0]
    root.name = "root"
    root.head = (0.0, 0.0, 0.0)
    root.tail = (0.0, 0.0, 10.0)
    child = bones.new("arm")
    child.head = (0.0, 0.0, 10.0)
    child.tail = (0.0, 0.0, 20.0)
    child.parent = root
    bpy.ops.object.mode_set(mode="OBJECT")

    bpy.ops.mesh.primitive_cube_add(size=2.0, location=(0.0, 0.0, 15.0))
    body = bpy.context.active_object
    lower = body.vertex_groups.new(name="root")
    upper = body.vertex_groups.new(name="arm")
    matrix = body.matrix_world
    for vertex in body.data.vertices:
        world_z = (matrix @ vertex.co).z
        group = lower if world_z < 15.0 else upper
        group.add([vertex.index], 1.0, "REPLACE")
    modifier = body.modifiers.new("Armature", "ARMATURE")
    modifier.object = arm

    bpy.context.view_layer.objects.active = arm
    bpy.ops.object.mode_set(mode="POSE")
    bone = arm.pose.bones["arm"]
    bone.rotation_mode = "XYZ"
    for frame, angle in ((1, 0.0), (12, 0.8), (24, 0.0)):
        bone.rotation_euler = (0.0, angle, 0.0)
        bone.keyframe_insert("rotation_euler", frame=frame)
    bpy.ops.object.mode_set(mode="OBJECT")


def export_glb(path):
    options = {
        "filepath": path,
        "export_format": "GLB",
        "export_animations": True,
        "export_yup": True,
        "export_skins": True,
    }
    try:
        bpy.ops.export_scene.gltf(**options)
    except TypeError:
        # Older or newer Blender may not know every option; fall back to the
        # core three so the export still happens.
        bpy.ops.export_scene.gltf(
            filepath=path, export_format="GLB", export_animations=True
        )


def main():
    argv = args_after_dash_dash()
    out = None
    save_blend = None
    fixture = "--fixture" in argv
    if "--out" in argv:
        out = os.path.abspath(argv[argv.index("--out") + 1])
    if "--save-blend" in argv:
        save_blend = os.path.abspath(argv[argv.index("--save-blend") + 1])
    if out is None and save_blend is None and not fixture:
        fail("nothing to do: pass --out FILE.glb, --fixture or --save-blend FILE.blend")

    try:
        if fixture or save_blend:
            make_fixture()
        if save_blend:
            bpy.ops.wm.save_as_mainfile(filepath=save_blend)
        if out:
            export_glb(out)
            print("BRIDGE_OK {}".format(out))
    except Exception as error:
        fail(str(error))


main()
