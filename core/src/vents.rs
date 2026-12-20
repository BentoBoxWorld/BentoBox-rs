//! Sulfur vents: deterministic generation of potent sulfur structures in the sea floor.
//!
//! Each vent is placed 3 blocks below the sea surface with a potent sulfur cap over a magma
//! block over sulfur. Vents come in four shapes (chimney, mound, twin, crag) and are placed
//! deterministically from chunk coordinates, not live RNG, so they are always the same.

use crate::sea::hash;

/// A vent shape, with its blocks' positions relative to the cap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VentShape {
    /// A slim chimney with a single lopsided sulfur shoulder.
    Chimney { side_offset: (i32, i32) },
    /// A rounded sulfur mound with the cap poking out of the top.
    Mound {
        shoulders: [bool; 4], // north, south, east, west
        diagonals: [bool; 4], // nw, ne, sw, se
    },
    /// Two caps at different heights on a shared sulfur outcrop.
    Twin { second_offset: (i32, i32), second_depth: i32 },
    /// A craggy vent with optional sulfur spikes.
    Crag { shoulder_spikes: [bool; 4] },
}

/// A vent to place in the sea. All positions are world coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vent {
    pub x: i32,
    pub cap_y: i32,
    pub z: i32,
    pub shape: VentShape,
}

/// Determines if a chunk should have a sulfur vent and what shape it has, based on the
/// chunk coordinates and the vent chance. Returns None if no vent should be placed.
pub fn vent_for_chunk(chunk_x: i32, chunk_z: i32, chance_percent: u32) -> Option<Vent> {
    if chance_percent == 0 {
        return None;
    }

    // Use the chunk hash to decide if this chunk has a vent.
    let chunk_hash = hash(chunk_x, chunk_z, 0xF200);
    if (chunk_hash % 100) >= chance_percent {
        return None;
    }

    // Position within the chunk (keeping 1 block away from edges so shoulders fit).
    let local_x = ((chunk_hash >> 8) % 14) as i32 + 1;
    let local_z = ((chunk_hash >> 16) % 14) as i32 + 1;
    let x = (chunk_x << 4) + local_x;
    let z = (chunk_z << 4) + local_z;

    // Choose a shape deterministically.
    let shape_choice = (chunk_hash >> 24) % 4;
    let shape = match shape_choice {
        0 => {
            let side_idx = (chunk_hash >> 26) % 4;
            let side_offset = [(1, 0), (-1, 0), (0, 1), (0, -1)][side_idx as usize];
            VentShape::Chimney { side_offset }
        }
        1 => {
            // Mound: each of 4 sides has a 75% chance of a shoulder block.
            let shoulders = [(chunk_hash >> 26) % 4 < 3, ((chunk_hash >> 26) + 1) % 4 < 3, ((chunk_hash >> 26) + 2) % 4 < 3, ((chunk_hash >> 26) + 3) % 4 < 3];
            let diagonals = [
                (chunk_hash >> 28).is_multiple_of(2),
                ((chunk_hash >> 28) + 1).is_multiple_of(2),
                ((chunk_hash >> 28) + 2).is_multiple_of(2),
                ((chunk_hash >> 28) + 3).is_multiple_of(2),
            ];
            VentShape::Mound { shoulders, diagonals }
        }
        2 => {
            // Twin: second cap at a diagonal offset, one level down.
            let second_dx = if (chunk_hash >> 26).is_multiple_of(2) { 1 } else { -1 };
            let second_dz = if (chunk_hash >> 27).is_multiple_of(2) { 1 } else { -1 };
            VentShape::Twin { second_offset: (second_dx, second_dz), second_depth: 1 }
        }
        _ => {
            // Crag: shoulders with optional spikes (50% each).
            let shoulder_spikes = [
                (chunk_hash >> 26).is_multiple_of(2),
                ((chunk_hash >> 26) + 1).is_multiple_of(2),
                ((chunk_hash >> 26) + 2).is_multiple_of(2),
                ((chunk_hash >> 26) + 3).is_multiple_of(2),
            ];
            VentShape::Crag { shoulder_spikes }
        }
    };

    Some(Vent { x, cap_y: 0, z, shape })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vent_chance_works() {
        // With 0% chance, no vents.
        assert_eq!(vent_for_chunk(0, 0, 0), None);

        // With 100% chance, every chunk has a vent.
        for chunk_x in -5..5 {
            for chunk_z in -5..5 {
                assert!(vent_for_chunk(chunk_x, chunk_z, 100).is_some());
            }
        }
    }

    #[test]
    fn vent_positions_stay_in_chunk() {
        // Vents must be placed 1 block away from chunk edges.
        for chunk_x in -10..10 {
            for chunk_z in -10..10 {
                if let Some(vent) = vent_for_chunk(chunk_x, chunk_z, 100) {
                    let chunk_start_x = chunk_x << 4;
                    let chunk_start_z = chunk_z << 4;
                    assert!(
                        vent.x > chunk_start_x && vent.x < chunk_start_x + 15,
                        "vent x {} outside chunk [{}..{})",
                        vent.x,
                        chunk_start_x + 1,
                        chunk_start_x + 15
                    );
                    assert!(
                        vent.z > chunk_start_z && vent.z < chunk_start_z + 15,
                        "vent z {} outside chunk [{}..{})",
                        vent.z,
                        chunk_start_z + 1,
                        chunk_start_z + 15
                    );
                }
            }
        }
    }

    #[test]
    fn vent_shape_is_chosen_deterministically() {
        // Same chunk always gets the same shape.
        let vent1 = vent_for_chunk(5, 10, 100);
        let vent2 = vent_for_chunk(5, 10, 100);
        assert_eq!(vent1, vent2);
    }
}
