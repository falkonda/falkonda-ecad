//! Text of files that forgot to say what their letters mean. Fonts of Windows and those with the
//! same sizes have the letters in one order, from the space as number 3, and such files name them
//! by that number. Another font could have another order, so the widths of the letters have to be
//! those of the usual fonts.

/// How wide the letters from the space to `~` are, in thousandths of their size: Arial and Times,
/// each plain and bold.
const WIDE: [[u16; 95]; 4] = [
    [
        278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556,
        556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722,
        722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722,
        667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556,
        556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500,
        500, 334, 260, 334, 584,
    ],
    [
        278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556,
        556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722,
        722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722,
        667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611,
        611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556,
        500, 389, 280, 389, 584,
    ],
    [
        250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500,
        500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667,
        722, 611, 556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722,
        722, 944, 722, 722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500,
        500, 278, 278, 500, 278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500,
        444, 480, 200, 480, 541,
    ],
    [
        250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278, 500, 500,
        500, 500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, 930, 722, 667, 722,
        722, 667, 611, 778, 778, 389, 500, 778, 667, 944, 722, 778, 611, 778, 722, 556, 667, 722,
        722, 1000, 722, 722, 667, 333, 278, 333, 581, 500, 333, 500, 556, 444, 556, 444, 333, 500,
        556, 278, 333, 556, 278, 833, 556, 500, 556, 556, 444, 389, 333, 556, 500, 722, 500, 500,
        444, 394, 220, 394, 520,
    ],
];

/// A letter that the file only gives a number: that number and how wide the letter is.
pub type Number = (u32, f64);

fn letter(code: u32) -> Option<char> {
    (3..98).contains(&code).then(|| char::from_u32(code + 29)).flatten()
}

/// What the numbers mean, if the widths of all letters on the page say that they are in the usual
/// order. A few alike could be by chance.
pub fn meaning(all: &[Number]) -> impl Fn(Number) -> Option<char> + use<> {
    let mut seen: Vec<Number> =
        all.iter().copied().filter(|(code, _)| letter(*code).is_some()).collect();
    seen.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    seen.dedup_by(|a, b| a.0 == b.0 && (a.1 - b.1).abs() < 1.0);
    let is_right = |(code, wide): &Number| {
        WIDE.iter().any(|w| (f64::from(w[*code as usize - 3]) - wide).abs() < 2.0)
    };
    // Digits are all of one width, so only the others tell.
    let telling = seen.iter().filter(|(code, _)| !(19..29).contains(code)).count();
    let right = seen.iter().filter(|n| is_right(n)).count();
    // Another font for a few signs can be there too. Those stay unknown.
    let is_usual = telling >= 8 && right * 5 >= seen.len() * 4;
    move |n| letter(n.0).filter(|_| is_usual && is_right(&n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_found_by_their_widths() {
        let text = "SOP8 Package Outline Dimensions";
        let numbers: Vec<Number> =
            text.chars().map(|c| (c as u32 - 29, f64::from(WIDE[1][c as usize - 32]))).collect();
        let find = meaning(&numbers);
        let read: String = numbers.iter().filter_map(|n| find(*n)).collect();
        assert_eq!(read, text);
        // The same numbers with other widths are another font.
        let other: Vec<Number> = numbers.iter().map(|n| (n.0, n.1 + 40.0)).collect();
        assert!(meaning(&other)(other[0]).is_none());
    }
}
