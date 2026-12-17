use arraycraft::{
    Element, Geometry, Project, analyze, delays_us, example, generate, normalized_weights,
    response, validate,
};
use num_complex::Complex64;
use std::f64::consts::{PI, TAU};

fn close(a: f64, b: f64, eps: f64) {
    assert!(
        (a - b).abs() < eps,
        "{a} differs from {b} by more than {eps}"
    );
}

fn with_geometry(layout: Geometry) -> Project {
    Project {
        elements: generate(&layout).unwrap(),
        ..example()
    }
}

#[test]
fn geometry_generators_preserve_order_and_units() {
    let ring = generate(&Geometry::Ring {
        count: 4,
        radius_mm: 15.,
    })
    .unwrap();
    assert_eq!(ring[0].id, "M1");
    assert_eq!(ring[0].position_mm, [15., 0., 0.]);
    close(ring[1].position_mm[1], 15., 1e-12);
    let line = generate(&Geometry::Line {
        count: 2,
        spacing_mm: 12.,
    })
    .unwrap();
    assert_eq!(line[0].position_mm, [0., -6., 0.]);
    assert_eq!(line[1].position_mm, [0., 6., 0.]);
    let grid = generate(&Geometry::Grid {
        rows: 2,
        cols: 3,
        spacing_mm: 15.,
    })
    .unwrap();
    assert_eq!(grid.len(), 6);
    assert_eq!(grid[0].position_mm, [-15., -7.5, 0.]);
    assert_eq!(grid[1].position_mm, [0., -7.5, 0.]);
    assert_eq!(grid[5].position_mm, [15., 7.5, 0.]);
    let json = r#"{"kind":"custom","positions_mm":[[1,2,3],[4,5,-6]]}"#;
    let custom = generate(&serde_json::from_str(json).unwrap()).unwrap();
    assert_eq!(custom[1].position_mm, [4., 5., -6.]);
}

#[test]
fn default_layout_uses_true_time_delays_with_a_causal_offset() {
    let p = example();
    let r = analyze(&p).unwrap();
    close(r.aperture_mm, 50., 1e-12);
    close(r.min_spacing_mm.unwrap(), 25., 1e-12);
    close(r.spacing_limit_hz.unwrap(), 6860., 1e-10);
    let exact = [50., 37.5, 12.5, 0., 12.5, 37.5];
    for (i, delta) in exact.iter().enumerate() {
        close(r.delays_us[i], delta * 1e3 / 343., 1e-12);
    }
    for hz in [50., 1_000., 4_000., 8_000., 24_000.] {
        // A causal common delay of 25 mm / c remains in the complex output.
        let z = response(&p, 0., 0., hz).unwrap();
        let expected = Complex64::from_polar(1., -TAU * hz * 0.025 / 343.);
        close((z - expected).norm(), 0., 1e-12);
    }
    assert_eq!(r.peak_deg, 0.);
    assert_eq!(r.azimuth_db.len(), 360);
    assert_eq!(r.elevation_db.len(), 181);
    assert_eq!(r.sphere_db.len(), 37);
    assert!(r.sphere_db.iter().all(|row| row.len() == 72));
    assert_eq!(r.sweep.len(), 49);
    assert_eq!(r.sweep[36].frequency_hz, p.frequency_hz);
    assert_eq!(r.sweep[36].beamwidth_deg, r.beamwidth_deg);
    assert!(r.warnings.is_empty());
    assert!(
        r.beamwidth_deg
            .is_some_and(|deg| (71.5..71.7).contains(&deg))
    );
    assert!(r.sidelobe_db.is_some_and(|db| (-6.8..-6.7).contains(&db)));
    for db in r
        .azimuth_db
        .iter()
        .chain(&r.elevation_db)
        .chain(r.sphere_db.iter().flatten())
    {
        assert!((-120.0..=0.0).contains(db));
    }
}

#[test]
fn independent_ula_dirichlet_kernel_at_off_axis_angles() {
    let p = with_geometry(Geometry::Line {
        count: 4,
        spacing_mm: 20.,
    });
    for az in [5_f64, 35., 60., 90., 172.] {
        for hz in [1e3, 4e3, 8e3] {
            let a = PI * hz * 0.02 * az.to_radians().sin() / 343.;
            let expected = (4. * a).sin() / (4. * a.sin());
            let z = response(&p, az, 0., hz).unwrap();
            close(z.re, expected, 1e-12);
            close(z.im, 0., 1e-12);
        }
    }
    let r = analyze(&p).unwrap();
    close(r.sidelobe_db.unwrap(), 0., 1e-8);
    assert!(r.warnings.iter().any(|m| m.contains("等高峰")));
    close(r.azimuth_db[60], -12.4221545, 1e-7);
}

#[test]
fn arbitrary_3d_plane_wave_arrival_and_elevation() {
    let mut p = with_geometry(Geometry::Custom {
        positions_mm: vec![[0., 0., -10.], [0., 0., 10.], [10., 0., 20.]],
    });
    p.elevation_deg = 90.;
    let delays = delays_us(&p).unwrap();
    close(delays[0], 0., 1e-12);
    close(delays[1], 20e3 / 343., 1e-12);
    close(delays[2], 30e3 / 343., 1e-12);
    let r = analyze(&p).unwrap();
    close(r.elevation_db[180], 0., 1e-10);
    assert!(r.beamwidth_deg.is_none());
    assert!(r.sidelobe_db.is_none());
    for az in [1., 100., 180., 359.] {
        close(response(&p, az, 90., 1234.).unwrap().norm(), 1., 1e-12);
    }
}

#[test]
fn spherical_field_uses_centroid_distance_and_converges_to_far_field() {
    let mut p = with_geometry(Geometry::Custom {
        positions_mm: vec![[-25., 0., 0.], [25., 0., 0.]],
    });
    p.focus_mm = Some(100.);
    let z = response(&p, 0., 0., 4e3).unwrap();
    let amplitude = 0.5 * (100. / 125. + 100. / 75.);
    close(z.norm(), amplitude, 1e-12);
    close(delays_us(&p).unwrap()[1], 50e3 / 343., 1e-12);
    let mut moved = p.clone();
    for e in &mut moved.elements {
        e.position_mm[0] += 1000.;
        e.position_mm[1] += 2500.;
        e.position_mm[2] -= 400.;
    }
    close(
        (z - response(&moved, 0., 0., 4e3).unwrap()).norm(),
        0.,
        1e-12,
    );
    let mut f = example();
    f.azimuth_deg = 35.;
    let mut near = f.clone();
    near.focus_mm = Some(1e10);
    for az in [0., 35., 140., 205.] {
        let zn = response(&near, az, 10., 4e3).unwrap();
        let zf = response(&f, az, 10., 4e3).unwrap();
        close((zn - zf).norm(), 0., 1e-7);
    }
}

#[test]
fn cardioid_orientation_gain_phase_and_delay() {
    let mut p = with_geometry(Geometry::Custom {
        positions_mm: vec![[0., 0., 0.]],
    });
    p.elements[0].pattern = "cardioid".into();
    p.elements[0].axis = [0., 90., 0.];
    close(response(&p, 90., 0., 1e3).unwrap().norm(), 1., 1e-12);
    close(response(&p, 0., 0., 1e3).unwrap().norm(), 0.5, 1e-12);
    close(response(&p, 270., 0., 1e3).unwrap().norm(), 0., 1e-12);
    let mut p = with_geometry(Geometry::Line {
        count: 2,
        spacing_mm: 10.,
    });
    p.elements[0].gain_db = 20. * 2f64.log10();
    p.elements[1].weight = 2.;
    p.elements[1].phase_deg = 180.;
    close(normalized_weights(&p).unwrap()[0], 0.5, 1e-12);
    close(response(&p, 0., 0., 1e3).unwrap().norm(), 0., 1e-12);
    p.elements[1].delay_us = 500.;
    close(response(&p, 0., 0., 1e3).unwrap().norm(), 1., 1e-12);
    close(response(&p, 0., 0., 2e3).unwrap().norm(), 0., 1e-12);
}

#[test]
fn field_invariant_under_sound_to_rf_scaling() {
    let p = example();
    let mut radio = p.clone();
    radio.speed_m_s = 299_792_458.;
    radio.frequency_hz *= radio.speed_m_s / p.speed_m_s;
    for az in [0., 45., 160., 265.] {
        let reference = response(&p, az, 0., p.frequency_hz).unwrap();
        let actual = response(&radio, az, 0., radio.frequency_hz).unwrap();
        close((actual - reference).norm(), 0., 1e-12);
    }
}

#[test]
fn no_false_width_or_sidelobe_for_single_omni() {
    let p = with_geometry(Geometry::Custom {
        positions_mm: vec![[1., 2., 3.]],
    });
    let r = analyze(&p).unwrap();
    assert!(r.beamwidth_deg.is_none());
    assert!(r.sidelobe_db.is_none());
    assert!(r.min_spacing_mm.is_none());
    assert!(r.spacing_limit_hz.is_none());
    assert!(r.azimuth_db.iter().all(|&v| v == 0.));
    assert!(r.sweep.iter().all(|s| s.beamwidth_deg.is_none()));
}

#[test]
fn tolerances_errors_and_warning_boundaries() {
    assert!(
        generate(&Geometry::Line {
            count: 0,
            spacing_mm: 10.
        })
        .is_err()
    );
    assert!(
        generate(&Geometry::Grid {
            rows: usize::MAX,
            cols: 2,
            spacing_mm: 5.
        })
        .is_err()
    );
    assert!(
        generate(&Geometry::Ring {
            count: 6,
            radius_mm: -2.
        })
        .is_err()
    );
    let mut p = example();
    p.frequency_hz = 8e3;
    assert!(
        analyze(&p)
            .unwrap()
            .warnings
            .iter()
            .any(|s| s.contains("混叠"))
    );
    p.focus_mm = Some(25.);
    assert!(validate(&p).is_err());
    p.focus_mm = None;
    p.elements[0].position_mm = p.elements[1].position_mm;
    assert!(validate(&p).is_err());
    for e in &mut p.elements {
        e.weight = 0.;
    }
    p.elements[0].position_mm = [25., 0., 0.];
    assert!(validate(&p).is_err());
    p.elements[0].weight = 1.;
    p.speed_m_s = f64::NAN;
    assert!(validate(&p).is_err());
    p.speed_m_s = 343.;
    p.elements[0].phase_deg = f64::INFINITY;
    assert!(validate(&p).is_err());
}

#[test]
fn json_round_trip_and_optional_fields() {
    let p = example();
    let text = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), p);
    let e: Element = serde_json::from_str(r#"{"id":"M1","position_mm":[0,0,0]}"#).unwrap();
    assert_eq!(e, Element::new("M1", [0.; 3]));
    let unsupported = r#"{"id":"M1","position_mm":[0,0,0],"gian_db":42}"#;
    assert!(serde_json::from_str::<Element>(unsupported).is_err());
}

#[test]
fn analytic_cardioid_half_power_across_zero_azimuth() {
    let mut p = with_geometry(Geometry::Custom {
        positions_mm: vec![[0.; 3]],
    });
    p.azimuth_deg = -1.;
    let (s, c) = p.azimuth_deg.to_radians().sin_cos();
    p.elements[0].pattern = "cardioid".into();
    p.elements[0].axis = [c, s, 0.];
    let r = analyze(&p).unwrap();
    assert_eq!(r.peak_deg, 359.);
    let width = 2. * (2f64.sqrt() - 1.).acos().to_degrees();
    close(r.beamwidth_deg.unwrap(), width, 0.005);
    assert!(r.sidelobe_db.is_none());
    close(r.azimuth_db[179], -120., 1e-10);
}

#[test]
fn disabled_neighbors_do_not_hide_spatial_sampling_risk() {
    let mut p = example();
    for i in [1, 2, 4, 5] {
        p.elements[i].weight = 0.;
    }
    p.sample_rate_hz = 8000;
    let r = analyze(&p).unwrap();
    close(r.min_spacing_mm.unwrap(), 25., 1e-12);
    close(r.spacing_limit_hz.unwrap(), 3430., 1e-10);
    assert!(r.warnings.iter().any(|m| m.contains("混叠")));
    assert!(r.warnings.iter().any(|m| m.contains("采样率")));
    assert_eq!(r.weights, [0.5, 0., 0., 0.5, 0., 0.]);
}

#[test]
fn survey_always_stays_in_the_supported_band_and_includes_the_exact_input() {
    let mut p = with_geometry(Geometry::Custom {
        positions_mm: vec![[0.; 3]],
    });
    for hz in [1e-3, 1.7e-3, 2e-3, 7e-3, 8e-3, 1e6, 5e11, 6e11, 1e12] {
        p.frequency_hz = hz;
        let r = analyze(&p).unwrap();
        assert_eq!(r.sweep.len(), 49);
        assert_eq!(r.sweep.iter().filter(|s| s.frequency_hz == hz).count(), 1);
        for s in &r.sweep {
            assert!(response(&p, 0., 0., s.frequency_hz).is_ok(), "{s:?}");
        }
        for pair in r.sweep.windows(2) {
            close(
                pair[1].frequency_hz / pair[0].frequency_hz,
                2f64.powf(1. / 12.),
                1e-12,
            );
        }
    }
}

#[test]
fn cancellation_cannot_produce_an_artificial_lobe() {
    let mut p = with_geometry(Geometry::Custom {
        positions_mm: vec![[0., 0., -10.], [0., 0., 10.]],
    });
    p.elements[1].phase_deg = 180.;
    p.azimuth_deg = 37.;
    let r = analyze(&p).unwrap();
    assert!(r.azimuth_db.iter().all(|&x| x == -120.));
    assert!(r.elevation_db.iter().any(|&x| x > -1.));
    assert!(r.beamwidth_deg.is_none() && r.sidelobe_db.is_none());
    assert_eq!(r.peak_deg, 37.);
    assert!(r.warnings.iter().any(|s| s.contains("接近零")));
    p.speed_m_s = 1e12;
    p.frequency_hz = 1e-3;
    assert!(analyze(&p).is_err());
}

#[test]
fn common_time_offset_and_whole_cycles_do_not_corrupt_relative_phase() {
    let mut p = example();
    p.speed_m_s = 299_792_458.;
    p.frequency_hz = 2.4e9;
    let reference = delays_us(&p).unwrap();
    for e in &mut p.elements {
        e.delay_us = 1e9;
    }
    assert_eq!(reference, delays_us(&p).unwrap());
    close(
        response(&p, 0., 0., p.frequency_hz).unwrap().norm(),
        1.,
        1e-12,
    );
    let mut p = with_geometry(Geometry::Line {
        count: 2,
        spacing_mm: 0.02,
    });
    p.elements[1].phase_deg = 180.;
    p.elements[1].delay_us = 1e9;
    close(response(&p, 0., 0., 1e6).unwrap().norm(), 0., 1e-12);
}

#[test]
fn unresolvable_phase_precision_is_rejected() {
    let mut p = with_geometry(Geometry::Custom {
        positions_mm: vec![[-1e7, 0., 0.], [-1., 1e7, 0.], [1e7, 0., -1e7]],
    });
    p.speed_m_s = 0.001;
    p.frequency_hz = 1e12;
    assert!(analyze(&p).unwrap_err().contains("精度"));
    assert!(response(&p, 37., 25., p.frequency_hz).is_err());
}
