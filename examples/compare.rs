//! Compare ideal six-channel geometries at equal maximum pair distance.
//! Run with cargo run --release --locked --example compare -- [aperture_mm] [frequency_hz]
use arraycraft::{Geometry, analyze, example, generate};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let number = |input: Option<String>, default: f64| -> Result<f64, String> {
        let Some(text) = input else {
            return Ok(default);
        };
        text.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n > 0.)
            .ok_or_else(|| format!("请输入有限的正数，收到 {text}"))
    };
    let aperture = number(args.next(), 50.)?;
    let mut p = example();
    p.frequency_hz = number(args.next(), p.frequency_hz)?;
    if args.next().is_some() {
        return Err("用法为 compare [孔径 mm] [频率 Hz]".into());
    }
    let layouts = [
        (
            "六元线阵",
            Geometry::Line {
                count: 6,
                spacing_mm: aperture / 5.,
            },
        ),
        (
            "2×3 面阵",
            Geometry::Grid {
                rows: 2,
                cols: 3,
                spacing_mm: aperture / 5_f64.sqrt(),
            },
        ),
        (
            "六元圆阵",
            Geometry::Ring {
                count: 6,
                radius_mm: aperture / 2.,
            },
        ),
    ];
    println!(
        "{} mm · {} Hz · 方位 0° · 俯仰 0° · 等权远场",
        aperture, p.frequency_hz
    );
    let show = |v: Option<f64>, unit: &str| v.map_or("—".into(), |x| format!("{x:.2}{unit}"));
    for (name, layout) in layouts {
        p.elements = generate(&layout)?;
        let r = analyze(&p)?;
        println!(
            "{name}   半功率宽度 {}   最高副瓣 {}   半波长参考 {}   {}",
            show(r.beamwidth_deg, "°"),
            show(r.sidelobe_db, " dB"),
            show(r.spacing_limit_hz, " Hz"),
            r.warnings.join(" / ")
        );
    }
    Ok(())
}
