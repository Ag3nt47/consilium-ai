"""A test part for the FreeCAD adapter: an L bracket with two holes, saved as a project, STEP and STL.

Meant to be run by FreeCAD itself, with no window:
    freecadcmd freecad-bracket.py
It writes harness_bracket.FCStd, .step and .stl beside this file.
"""
import os
import sys
import traceback

import FreeCAD
import MeshPart
import Part
from FreeCAD import Placement, Rotation, Vector

# The sizes, in millimetres: change these for another bracket. The saved project keeps them as
# the sizes of its parts, so they can also be changed there.
WIDTH, LENGTH, HEIGHT, THICK, HOLE = 40, 60, 50, 5, 6


def build():
    out = os.path.dirname(os.path.abspath(__file__))
    doc = FreeCAD.newDocument("HarnessBracket")

    def add(kind, name, **values):
        thing = doc.addObject("Part::" + kind, name)
        for key, value in values.items():
            setattr(thing, key, value)
        return thing

    base = add("Box", "Base", Length=LENGTH, Width=WIDTH, Height=THICK)
    wall = add("Box", "Wall", Length=THICK, Width=WIDTH, Height=HEIGHT)
    foot = add("Cylinder", "FootHole", Radius=HOLE / 2, Height=THICK)
    foot.Placement.Base = Vector(LENGTH - 15, WIDTH / 2, 0)
    side = add("Cylinder", "WallHole", Radius=HOLE / 2, Height=THICK)
    side.Placement = Placement(Vector(0, WIDTH / 2, HEIGHT - 15), Rotation(Vector(0, 1, 0), 90))
    solid = add("MultiFuse", "Solid", Shapes=[base, wall])
    holes = add("MultiFuse", "Holes", Shapes=[foot, side])
    part = add("Cut", "Bracket", Base=solid, Tool=holes)
    doc.recompute()

    paths = [os.path.join(out, "harness_bracket." + ending) for ending in ("FCStd", "step", "stl")]
    doc.saveAs(paths[0])
    Part.export([part], paths[1])
    MeshPart.meshFromShape(Shape=part.Shape, LinearDeflection=0.1, AngularDeflection=0.3).write(paths[2])

    # Read the STEP file back, so a part that lost its shape on the way is noticed.
    back = Part.read(paths[1])
    if not back.isValid() or abs(back.Volume - part.Shape.Volume) > 1:
        raise ValueError("the STEP file does not hold the same part")
    for path in paths:
        print("wrote", path, os.path.getsize(path), "bytes")
    print("volume:", round(back.Volume, 1), "mm3, solids:", len(back.Solids))


# FreeCAD imports the script, so a `__name__ == "__main__"` check would skip the work. It also
# ends with exit code 0 when a script fails; sys.exit gives a failure an exit code of its own.
try:
    build()
except Exception:
    traceback.print_exc()
    sys.exit(1)
