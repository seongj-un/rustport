//! `java.util.Collections`.

use super::Random;

/// `Collections.shuffle(list, random)`.
pub fn shuffle<T>(list: &mut [T], random: &mut Random) {
    for size in (2..=list.len()).rev() {
        // A Java list has no more elements than an `int` counts.
        if let Ok(at) = random.next_int_below(size as i32) {
            list.swap(size - 1, at as usize);
        }
    }
}
