//! The Numbers lesson, a port of keybr.com's `NumbersLesson`
//! (packages/keybr-lesson/lib/numbers.ts). A lesson is groups of three to
//! six digits joined by single spaces, and ends with the group that brings
//! it to 50 digits or more; the fragment length setting does not apply.
//! A group's first digit is 1 to 9, picked by Benford's law (keybr.com's
//! default, with no setting here); the others are 0 to 9, uniform. A digit
//! equal to the one before it in the group is drawn again.
//!
//! The draws come in keybr.com's order: a group's length, then one draw
//! per digit attempt. The PRNG is the crate's `SimpleRng`, not keybr.com's,
//! so a seed does not give keybr.com's text.

use super::rng::SimpleRng;

/// The digits a Numbers lesson teaches, in keybr.com's `Letter.digits`
/// order.
pub const DIGITS: [char; 10] = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'];

/// The chance that a number's leading digit is 1, 2, ... 9 (Benford's
/// law): the frequencies of keybr.com's `Letter.digits`
/// (packages/keybr-phonetic-model/lib/letter.ts).
const BENFORD: [f64; 9] = [
    0.301, 0.176, 0.125, 0.097, 0.079, 0.067, 0.058, 0.051, 0.046,
];

/// A lesson ends with the group that brings it to this many digits.
const MIN_DIGITS: usize = 50;

/// One Numbers lesson's text.
pub(super) fn numbers_lesson(rng: &mut SimpleRng) -> String {
    let mut groups = Vec::new();
    let mut digits = 0;
    while digits < MIN_DIGITS {
        let group = next_group(rng);
        digits += group.len();
        groups.push(group);
    }
    groups.join(" ")
}

/// One group of 3 to 6 digits: keybr.com's `nextWord`.
fn next_group(rng: &mut SimpleRng) -> String {
    let length = (3.0 + rng.next_f64() * 4.0) as usize;
    let mut group = String::with_capacity(length);
    let mut last = None;
    for i in 0..length {
        let digit = loop {
            let digit = if i == 0 {
                leading_digit(rng)
            } else {
                DIGITS[(rng.next_f64() * DIGITS.len() as f64) as usize]
            };
            if Some(digit) != last {
                break digit;
            }
        };
        group.push(digit);
        last = Some(digit);
    }
    group
}

/// A group's first digit, 1 to 9, weighted by `BENFORD`.
fn leading_digit(rng: &mut SimpleRng) -> char {
    rng.weighted_pick(DIGITS[1..].iter().copied().zip(BENFORD))
        .expect("nine digits to pick from")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_lessons_follow_keybrs_rules() {
        // Every rule of the text, over several seeds, plus the Benford
        // skew of the leading digits across all of them.
        let mut leading = [0usize; 10];
        for seed in [1, 2, 3, 42, 1234, 99_999, 0xdead_beef] {
            let mut rng = SimpleRng::with_seed(seed);
            let text = numbers_lesson(&mut rng);
            assert!(
                text.chars().all(|c| c == ' ' || c.is_ascii_digit()),
                "seed {seed}: only digits and spaces: {text}"
            );
            let groups: Vec<&str> = text.split(' ').collect();
            let digits: usize = groups.iter().map(|g| g.len()).sum();
            assert!(digits >= MIN_DIGITS, "seed {seed}: {digits} digits");
            let before_last = digits - groups.last().unwrap().len();
            assert!(
                before_last < MIN_DIGITS,
                "seed {seed}: one group too many: {text}"
            );
            for group in &groups {
                assert!(
                    (3..=6).contains(&group.len()),
                    "seed {seed}: group length {group:?}"
                );
                assert!(!group.starts_with('0'), "seed {seed}: leading 0 {group:?}");
                let bytes = group.as_bytes();
                assert!(
                    bytes.windows(2).all(|pair| pair[0] != pair[1]),
                    "seed {seed}: a digit twice in a row in {group:?}"
                );
                leading[usize::from(bytes[0] - b'0')] += 1;
            }
        }
        assert!(
            leading[1] > leading[9] * 2,
            "Benford favours 1 over 9: {leading:?}"
        );
    }
}
