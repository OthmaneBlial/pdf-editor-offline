//! PDF matrices: `[a b c d e f]` maps `(x, y)` to `(ax + cy + e, bx + dy + f)`.

pub(crate) type Matrix = [f64; 6];
pub(crate) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Apply `first`, then `second`.
pub(crate) fn then(first: Matrix, second: Matrix) -> Matrix {
    let [a, b, c, d, e, f] = first;
    let [g, h, i, j, k, l] = second;
    [
        a * g + b * i,
        a * h + b * j,
        c * g + d * i,
        c * h + d * j,
        e * g + f * i + k,
        e * h + f * j + l,
    ]
}

pub(crate) fn translate(x: f64, y: f64) -> Matrix {
    [1.0, 0.0, 0.0, 1.0, x, y]
}

pub(crate) fn invert(matrix: Matrix) -> Option<Matrix> {
    let [a, b, c, d, e, f] = matrix;
    let area = a * d - b * c;
    if !area.is_finite() || area.abs() < 1e-14 {
        return None;
    }
    let inverse = [
        d / area,
        -b / area,
        -c / area,
        a / area,
        (c * f - d * e) / area,
        (b * e - a * f) / area,
    ];
    inverse
        .iter()
        .all(|value| value.is_finite())
        .then_some(inverse)
}
