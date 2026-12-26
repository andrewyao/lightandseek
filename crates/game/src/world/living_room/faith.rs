//! The house keeps Christmas as a Christian home does: a verse from the
//! Bible on a plaque high on each wall beside a framed picture, a crèche
//! with Baby Jesus in the manger under the star, and lambs about the floor.

use super::{
    Aabb2, CUSHION, DARK_WOOD, Footprint, Kit, LOG, Material, Paint, STAR, Vec2, Vec3, paint, rect,
};

const PARCHMENT: Paint = paint([244, 232, 200], Material::Plain);
const GOLD: Paint = paint([212, 168, 64], Material::Metal);
const INK: Paint = paint([132, 24, 30], Material::Plain);
const HALO: Paint = paint([255, 224, 120], Material::Glow);
const STRAW: Paint = paint([222, 188, 96], Material::Fabric);
const WOOL: Paint = paint([248, 246, 238], Material::Fabric);
const FACE: Paint = paint([60, 48, 44], Material::Plain);
const SKIN: Paint = paint([238, 196, 160], Material::Plain);
const MARY: Paint = paint([60, 100, 190], Material::Fabric);
const JOSEPH: Paint = paint([128, 88, 52], Material::Fabric);
const SWADDLE: Paint = paint([250, 248, 240], Material::Fabric);

/// Four verses, King James Version, one to a wall.
const VERSES: [(&str, &str); 4] = [
    ("I AM THE LIGHT OF THE WORLD", "JOHN 8:12"),
    ("FOR UNTO US A CHILD IS BORN", "ISAIAH 9:6"),
    ("GLORY TO GOD IN THE HIGHEST", "LUKE 2:14"),
    ("BEHOLD THE LAMB OF GOD", "JOHN 1:29"),
];
/// Letters per line on a plaque.
const LINE: usize = 12;
/// One square of the lettering or a picture, in u.
const LETTER_CELL: f32 = 0.35;
const PICTURE_CELL: f32 = 0.9;
/// How far from a wall's middle its plaque and picture hang: clear of the
/// fireplace, sofa, bookcase, or window seat there.
const ALONG: f32 = 42.5;
/// The height the plaques and pictures centre on, under the garland.
const HUNG_AT: f32 = 18.5;

/// A verse and a picture on each wall, which side each takes changing
/// from wall to wall.
pub(super) fn walls(k: &mut Kit, h: f32) {
    let side = if k.turn.is_multiple_of(2) { 1.0 } else { -1.0 };
    let (verse, reference) = VERSES[usize::from(k.turn) % VERSES.len()];
    plaque(k, h, side * ALONG, verse, reference);
    let picture = PICTURES[usize::from(k.turn) % PICTURES.len()];
    framed(k, h, -side * ALONG, picture);
}

/// `verse` lettered over lines of `LINE`, `reference` under it in gold,
/// on parchment in a gold frame, centred `along` the north wall.
fn plaque(k: &mut Kit, h: f32, along: f32, verse: &str, reference: &str) {
    let mut lines = wrap(verse);
    lines.push(reference.to_owned());
    let mut rows: Vec<String> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            rows.extend(std::iter::repeat_n(String::new(), 3));
        }
        let ink = if i + 1 == lines.len() { 'g' } else { 'i' };
        for r in 0..GLYPH_ROWS {
            let row: Vec<String> = line
                .chars()
                .map(|c| glyph(c)[r].replace('#', &ink.to_string()))
                .collect();
            rows.push(row.join("."));
        }
    }
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    board(k, h, along, &rows, LETTER_CELL);
}

/// `art` in a gold frame centred `along` the north wall.
fn framed(k: &mut Kit, h: f32, along: f32, art: &[&str]) {
    board(k, h, along, art, PICTURE_CELL);
}

/// `rows` drawn at `cell` per square on a parchment board in a gold frame,
/// centred `along` the north wall at `HUNG_AT`.
fn board(k: &mut Kit, h: f32, along: f32, rows: &[&str], cell: f32) {
    let wall = -h;
    let wide = rows.iter().map(|r| r.len()).max().unwrap_or(0) as f32 * cell;
    let tall = rows.len() as f32 * cell;
    let (left, top) = (along - wide / 2.0, HUNG_AT + tall / 2.0);
    let margin = 1.0;
    let (x0, x1) = (left - margin, left + wide + margin);
    let (y0, y1) = (top - tall - margin, top + margin);
    k.slab(rect(x0, wall, x1, wall + 0.15), y0, y1, PARCHMENT);
    let rim = 0.5;
    for (bx, by) in [
        (rect(x0 - rim, wall, x1 + rim, wall + 0.35), (y1, y1 + rim)),
        (rect(x0 - rim, wall, x1 + rim, wall + 0.35), (y0 - rim, y0)),
        (rect(x0 - rim, wall, x0, wall + 0.35), (y0, y1)),
        (rect(x1, wall, x1 + rim, wall + 0.35), (y0, y1)),
    ] {
        k.slab(bx, by.0, by.1, GOLD);
    }
    for (r, row) in rows.iter().enumerate() {
        let y = top - (r + 1) as f32 * cell;
        let mut runs = row.chars().enumerate().peekable();
        while let Some((start, c)) = runs.next() {
            let mut end = start + 1;
            while runs.peek().is_some_and(|&(_, d)| d == c) {
                runs.next();
                end += 1;
            }
            let Some(p) = colour(c) else { continue };
            let (a, b) = (left + start as f32 * cell, left + end as f32 * cell);
            k.slab(rect(a, wall, b, wall + 0.25), y, y + cell, p);
        }
    }
}

/// What each picture and lettering square is painted. `.` is the board.
fn colour(c: char) -> Option<Paint> {
    Some(match c {
        'i' => INK,
        'g' => GOLD,
        'y' => paint([250, 210, 90], Material::Plain),
        'b' => paint([120, 176, 226], Material::Plain),
        'n' => paint([28, 40, 84], Material::Plain),
        'o' => paint([244, 150, 70], Material::Plain),
        'G' => paint([70, 140, 70], Material::Plain),
        'B' => paint([110, 70, 40], Material::Wood),
        'w' => paint([250, 250, 246], Material::Plain),
        'k' => paint([50, 40, 36], Material::Plain),
        's' => paint([236, 242, 250], Material::Plain),
        _ => return None,
    })
}

const PICTURES: [&[&str]; 4] = [
    // The cross on a hill at sunrise.
    &[
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbBBbbbbbbb",
        "bbbbbbbBBbbbbbbb",
        "bbbbbBBBBBBbbbbb",
        "bbbbbBBBBBBbbbbb",
        "bbbbbbbBBbbbbbbb",
        "oooooooBBooooooo",
        "oooyyyyBByyyyooo",
        "yyyyyyyBByyyyyyy",
        "GGGyyyyBByyyyGGG",
        "GGGGGGGGGGGGGGGG",
        "GGGGGGGGGGGGGGGG",
    ],
    // A dove with an olive sprig.
    &[
        "bbbbbbbbbbbbbbbb",
        "bbwwbbbbbbbbbbbb",
        "bbwwwwbbbbbbbbbb",
        "bbbwwwwbbbbbbbbb",
        "bbbbwwwwbbbwwbbb",
        "bbbbbwwwwwwwwwyb",
        "bwwwwwwwwwwwwbbb",
        "bbwwwwwwwwwwbbbb",
        "bbbbwwwwwwbbbbbb",
        "bbbbbbbGGGbbbbbb",
        "bbbbbbGGbGGbbbbb",
        "bbbbbbbbbbbbbbbb",
    ],
    // The star over the stable in Bethlehem.
    &[
        "nnnnnnnynnnnnnnn",
        "nnnnnnyyynnnnnnn",
        "nnnnyyyyyyynnnnn",
        "nnnnnnyyynnnnnnn",
        "nnnnnnynynnnnnnn",
        "nnnnnnnynnnnnnnn",
        "nnnnnnnynnnnnnnn",
        "nnnnnBBBBBnnnnnn",
        "nnnnBBBBBBBnnnnn",
        "nnnBBBBBBBBBnnnn",
        "nnnnBByyyBBnnnnn",
        "ssssssssssssssss",
    ],
    // The Lamb of God.
    &[
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbwwwwwwbbbb",
        "bbbbbwwwwwwwwbbb",
        "bbkkwwwwwwwwwbbb",
        "bkkkwwwwwwwwwbbb",
        "bbkkwwwwwwwwwbbb",
        "bbbbbwwwwwwwwbbb",
        "bbbbbkbkbbkbkbbb",
        "bbbbbkbkbbkbkbbb",
        "GGGGGGGGGGGGGGGG",
        "GGGGGGGGGGGGGGGG",
    ],
];

/// `verse` broken into lines of at most `LINE` letters, at spaces.
fn wrap(verse: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in verse.split(' ') {
        match lines.last_mut() {
            Some(line) if line.len() + 1 + word.len() <= LINE => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

const GLYPH_ROWS: usize = 7;

/// `c` in a five by seven grid, `#` inked. Anything unknown is blank.
fn glyph(c: char) -> [&'static str; GLYPH_ROWS] {
    match c {
        'A' => [
            ".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#",
        ],
        'B' => [
            "####.", "#...#", "#...#", "####.", "#...#", "#...#", "####.",
        ],
        'C' => [
            ".###.", "#...#", "#....", "#....", "#....", "#...#", ".###.",
        ],
        'D' => [
            "####.", "#...#", "#...#", "#...#", "#...#", "#...#", "####.",
        ],
        'E' => [
            "#####", "#....", "#....", "####.", "#....", "#....", "#####",
        ],
        'F' => [
            "#####", "#....", "#....", "####.", "#....", "#....", "#....",
        ],
        'G' => [
            ".###.", "#...#", "#....", "#.###", "#...#", "#...#", ".####",
        ],
        'H' => [
            "#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#",
        ],
        'I' => [
            ".###.", "..#..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
        'J' => [
            "..###", "...#.", "...#.", "...#.", "...#.", "#..#.", ".##..",
        ],
        'K' => [
            "#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#.", "#...#",
        ],
        'L' => [
            "#....", "#....", "#....", "#....", "#....", "#....", "#####",
        ],
        'M' => [
            "#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#",
        ],
        'N' => [
            "#...#", "#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#",
        ],
        'O' => [
            ".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###.",
        ],
        'P' => [
            "####.", "#...#", "#...#", "####.", "#....", "#....", "#....",
        ],
        'Q' => [
            ".###.", "#...#", "#...#", "#...#", "#.#.#", "#..#.", ".##.#",
        ],
        'R' => [
            "####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#",
        ],
        'S' => [
            ".####", "#....", "#....", ".###.", "....#", "....#", "####.",
        ],
        'T' => [
            "#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#..",
        ],
        'U' => [
            "#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###.",
        ],
        'V' => [
            "#...#", "#...#", "#...#", "#...#", "#...#", ".#.#.", "..#..",
        ],
        'W' => [
            "#...#", "#...#", "#...#", "#.#.#", "#.#.#", "#.#.#", ".#.#.",
        ],
        'X' => [
            "#...#", "#...#", ".#.#.", "..#..", ".#.#.", "#...#", "#...#",
        ],
        'Y' => [
            "#...#", "#...#", ".#.#.", "..#..", "..#..", "..#..", "..#..",
        ],
        'Z' => [
            "#####", "....#", "...#.", "..#..", ".#...", "#....", "#####",
        ],
        '0' => [
            ".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###.",
        ],
        '1' => [
            "..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
        '2' => [
            ".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####",
        ],
        '3' => [
            "####.", "....#", "....#", ".###.", "....#", "....#", "####.",
        ],
        '4' => [
            "...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#.",
        ],
        '5' => [
            "#####", "#....", "####.", "....#", "....#", "#...#", ".###.",
        ],
        '6' => [
            ".###.", "#....", "#....", "####.", "#...#", "#...#", ".###.",
        ],
        '7' => [
            "#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#...",
        ],
        '8' => [
            ".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###.",
        ],
        '9' => [
            ".###.", "#...#", "#...#", ".####", "....#", "....#", ".###.",
        ],
        ':' => [
            ".....", "..#..", "..#..", ".....", "..#..", "..#..", ".....",
        ],
        _ => [
            ".....", ".....", ".....", ".....", ".....", ".....", ".....",
        ],
    }
}

/// A stable open to the front with the star over its roof, Baby Jesus in
/// the manger, Mary kneeling and Joseph standing by, and a lamb lying in
/// the straw. Its back wall, its people, and its roof are solid.
pub(super) fn creche(k: &mut Kit, c: Vec2) {
    let (half, deep) = (6.0, 4.5);
    let back = c.y - deep;
    k.slab(
        rect(c.x - half, back, c.x + half, c.y + deep),
        0.0,
        0.15,
        STRAW,
    );
    k.block(rect(c.x - half, back, c.x + half, back + 0.6), 8.0, LOG);
    for x in [c.x - half + 0.4, c.x + half - 0.4] {
        k.pillar(Vec2::new(x, c.y + deep - 0.4), 0.35, 8.0, LOG);
    }
    k.platform(
        rect(
            c.x - half - 0.6,
            back - 0.3,
            c.x + half + 0.6,
            c.y + deep + 0.6,
        ),
        8.0,
        8.6,
        DARK_WOOD,
    );
    let star = Vec2::new(c.x, c.y);
    k.disc(star, 0.15, 8.6, 9.4, LOG);
    for (wide, tall) in [(0.5, 1.8), (1.8, 0.5)] {
        k.soft_slab(
            Aabb2::centered(star, Vec2::new(wide / 2.0, 0.2)),
            10.0 - tall / 2.0,
            10.0 + tall / 2.0,
            STAR,
        );
    }

    // The manger, its straw, and the child asleep in it.
    let crib = Vec2::new(c.x, c.y - 0.5);
    k.soft_block(Aabb2::centered(crib, Vec2::new(1.4, 0.8)), 1.4, DARK_WOOD);
    k.soft_slab(Aabb2::centered(crib, Vec2::new(1.3, 0.7)), 1.3, 1.6, STRAW);
    k.soft_slab(
        Aabb2::centered(crib + Vec2::new(-0.2, 0.0), Vec2::new(0.7, 0.35)),
        1.55,
        2.15,
        SWADDLE,
    );
    let head = Vec3::new(crib.x + 0.75, 1.9, crib.y);
    k.ball(head, 0.55, SKIN);
    k.disc(Vec2::new(head.x + 0.1, head.z), 0.55, 2.3, 2.36, HALO);

    figure(k, Vec2::new(c.x - 2.6, c.y - 0.8), 2.6, MARY, true);
    figure(k, Vec2::new(c.x + 2.8, c.y - 1.6), 3.6, JOSEPH, false);
    k.pillar(Vec2::new(c.x + 3.7, c.y - 1.0), 0.12, 4.6, LOG);
    lamb(k, Vec2::new(c.x + 1.6, c.y + 2.2), -1.0, true);
}

/// A robed figure `tall` at `at`: Mary in a veil and a halo, or Joseph.
fn figure(k: &mut Kit, at: Vec2, tall: f32, robe: Paint, veiled: bool) {
    let p = k.pt(at);
    k.b.solid(
        Footprint::Circle {
            center: p,
            radius: 0.9,
        },
        tall,
    );
    k.cone(at, 1.0, 0.0, tall, robe);
    let head = Vec3::new(at.x, tall + 0.3, at.y);
    k.ball(head, 0.8, SKIN);
    if veiled {
        k.lump(Vec3::new(at.x, tall + 0.45, at.y - 0.12), 0.95, robe);
        k.disc(
            Vec2::new(at.x, at.y - 0.3),
            0.6,
            tall + 0.9,
            tall + 0.95,
            HALO,
        );
    } else {
        k.lump(Vec3::new(at.x, tall + 0.6, at.y), 0.7, CUSHION);
    }
}

/// A woolly lamb at `at` looking toward `face` along x, standing or lying
/// down. Solid, so it is cover.
pub(super) fn lamb(k: &mut Kit, at: Vec2, face: f32, lying: bool) {
    let lift = if lying { 0.0 } else { 0.8 };
    let p = k.pt(at);
    k.b.solid(
        Footprint::Circle {
            center: p,
            radius: 1.1,
        },
        lift + 1.6,
    );
    if !lying {
        for (dx, dz) in [(-0.6, -0.4), (-0.6, 0.4), (0.6, -0.4), (0.6, 0.4)] {
            k.disc(at + Vec2::new(dx, dz), 0.15, 0.0, lift + 0.3, FACE);
        }
    }
    let body = Vec3::new(at.x, lift + 0.8, at.y);
    k.lump(body, 2.0, WOOL);
    for (dx, dz) in [(-0.5, 0.0), (0.4, 0.3), (0.2, -0.4)] {
        k.lump(Vec3::new(at.x + dx, lift + 1.3, at.y + dz), 1.0, WOOL);
    }
    let head = Vec3::new(at.x + face * 1.1, lift + 1.4, at.y);
    k.ball(head, 0.75, FACE);
    k.lump(
        Vec3::new(head.x - face * 0.1, head.y + 0.35, head.z),
        0.6,
        WOOL,
    );
    for dz in [-0.4, 0.4] {
        k.ball(
            Vec3::new(head.x - face * 0.15, head.y + 0.1, head.z + dz),
            0.35,
            FACE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_verse_wraps_to_plaque_lines_and_every_letter_has_a_glyph() {
        for (verse, reference) in VERSES {
            let lines = wrap(verse);
            assert!(lines.iter().all(|l| l.len() <= LINE), "{lines:?}");
            assert_eq!(lines.join(" "), verse);
            for c in verse.chars().chain(reference.chars()).filter(|&c| c != ' ') {
                assert!(glyph(c).iter().any(|r| r.contains('#')), "no glyph for {c}");
            }
        }
    }

    #[test]
    fn pictures_are_rectangles_of_known_colours() {
        for art in PICTURES {
            let wide = art[0].len();
            for row in art {
                assert_eq!(row.len(), wide);
                assert!(row.chars().all(|c| colour(c).is_some()), "{row}");
            }
        }
    }
}
