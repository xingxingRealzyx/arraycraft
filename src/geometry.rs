use crate::Element;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Geometry {
    Line {
        count: usize,
        spacing_mm: f64,
    },
    Ring {
        count: usize,
        radius_mm: f64,
    },
    Grid {
        rows: usize,
        cols: usize,
        spacing_mm: f64,
    },
    Custom {
        positions_mm: Vec<[f64; 3]>,
    },
}

pub(crate) const MAX_ELEMENTS: usize = 256;

fn positive(n: f64) -> bool {
    n.is_finite() && n > 0.
}

fn count(n: usize) -> Result<(), String> {
    if (1..=MAX_ELEMENTS).contains(&n) {
        Ok(())
    } else {
        Err(format!("阵元数量必须在 1 至 {MAX_ELEMENTS} 之间"))
    }
}

pub(crate) fn check_positions(elements: &[Element]) -> Result<(), String> {
    count(elements.len())?;
    for (i, e) in elements.iter().enumerate() {
        if e.position_mm
            .iter()
            .any(|x| !x.is_finite() || x.abs() > 1e7)
        {
            return Err(format!("第 {} 个阵元坐标超出 ±10⁷ mm 范围", i + 1));
        }
        for (j, other) in elements[..i].iter().enumerate() {
            if norm(sub(e.position_mm, other.position_mm)) < 1e-6 {
                return Err(format!(
                    "第 {} 与第 {} 个阵元重合或间距小于 1 nm",
                    j + 1,
                    i + 1
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) fn centroid(elements: &[Element]) -> [f64; 3] {
    let mut origin = [0.; 3];
    for e in elements {
        for (x, y) in origin.iter_mut().zip(e.position_mm) {
            *x += y;
        }
    }
    origin.map(|x| x / elements.len() as f64)
}

fn centered(i: usize, count: usize, spacing: f64) -> f64 {
    (i as f64 - (count - 1) as f64 / 2.) * spacing
}

/// Generate a layout in the XY plane or preserve the supplied custom coordinates.
/// Lines run along +Y. Rings start at +X and progress counter-clockwise.
/// Grids advance along +X first, then along +Y.
pub fn generate(geometry: &Geometry) -> Result<Vec<Element>, String> {
    let positions: Vec<_> = match geometry {
        Geometry::Line {
            count: n,
            spacing_mm,
        } => {
            count(*n)?;
            if !positive(*spacing_mm) {
                return Err("线阵间距必须为有限正数".into());
            }
            (0..*n)
                .map(|i| [0., centered(i, *n, *spacing_mm), 0.])
                .collect()
        }
        Geometry::Ring {
            count: n,
            radius_mm,
        } => {
            count(*n)?;
            if !positive(*radius_mm) {
                return Err("环阵半径必须为有限正数".into());
            }
            (0..*n)
                .map(|i| {
                    let (s, c) = (std::f64::consts::TAU * i as f64 / *n as f64).sin_cos();
                    [radius_mm * c, radius_mm * s, 0.]
                })
                .collect()
        }
        Geometry::Grid {
            rows,
            cols,
            spacing_mm,
        } => {
            let n = rows.checked_mul(*cols).ok_or("矩形阵列规模溢出")?;
            count(n)?;
            if !positive(*spacing_mm) {
                return Err("矩形阵间距必须为有限正数".into());
            }
            (0..n)
                .map(|i| {
                    [
                        centered(i % cols, *cols, *spacing_mm),
                        centered(i / cols, *rows, *spacing_mm),
                        0.,
                    ]
                })
                .collect()
        }
        Geometry::Custom { positions_mm } => {
            count(positions_mm.len())?;
            positions_mm.clone()
        }
    };
    let elements: Vec<_> = positions
        .into_iter()
        .enumerate()
        .map(|(i, p)| Element::new(format!("M{}", i + 1), p))
        .collect();
    check_positions(&elements)?;
    Ok(elements)
}
