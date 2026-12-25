// A test part for the OpenSCAD adapter: an L bracket with two holes.
//
//   openscad -o harness_bracket.stl openscad-bracket.scad
//
// A size can be changed without editing this file: put -D width=50 before -o.
width = 40;
length = 60;
height = 50;
thick = 5;
hole = 6;
$fn = 48;

difference() {
    union() {
        cube([length, width, thick]);
        cube([thick, width, height]);
    }
    translate([length - 15, width / 2, -1]) cylinder(d = hole, h = thick + 2);
    translate([-1, width / 2, height - 15]) rotate([0, 90, 0]) cylinder(d = hole, h = thick + 2);
}
