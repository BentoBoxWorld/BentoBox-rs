//! Island placement on a square spiral, the same walk Java BentoBox uses.

/// The grid position after `last`, where `spacing` is twice the island distance.
pub fn next_grid_location(last: (i32, i32), spacing: i32) -> (i32, i32) {
    let (mut x, mut z) = last;
    if x < z {
        if -x < z { x += spacing } else { z += spacing }
    } else if x > z {
        if -x >= z { x -= spacing } else { z -= spacing }
    } else if x <= 0 {
        z += spacing
    } else {
        z -= spacing
    }
    (x, z)
}

/// The centre of the grid square that holds the column `(x, z)`.
pub fn center_for(x: i32, z: i32, spacing: i32, start: (i32, i32)) -> (i32, i32) {
    let snap = |v: i32, s: i32| (v - s + spacing / 2).div_euclid(spacing) * spacing + s;
    (snap(x, start.0), snap(z, start.1))
}
