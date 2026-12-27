// SPDX-License-Identifier: GPL-3.0-only

    use super::{FxSource, Vector2, bake_route, in_range, route_strip_parameters};
    use augustus_eu4::interface::fx::FxUnit;

    #[test]
    fn trade_path_crosses_the_seam_through_its_authored_waypoint() {
        let mut points = [Vector2::new(96., 0.), Vector2::new(1., 2.), Vector2::new(5., 0.)];
        let path = bake_route(&mut points, 100.);
        assert!(path.contains(&Vector2::new(101., 2.)));
        assert_eq!(path.last(), Some(&Vector2::new(105., 0.)));
        assert!(path.windows(2).all(|pair| (pair[0].x - pair[1].x).abs() < 1.));
    }

    #[test]
    fn closest_core_range_wraps_across_the_map_seam() {
        assert!(in_range([1, 20], [98, 24], 100, 5.0));
        assert!(!in_range([1, 20], [98, 25], 100, 5.0));
    }

    #[test]
    fn route_effect_scalars_follow_the_source() {
        let source = FxSource {
            path: "route.shader".into(),
            units: vec![FxUnit {
                path: "route.shader".into(),
                text: r#"
                    VertexShader = {
                        MainCode Ribbon [[ Out.vScale = vInfo.y * 3.0f; ]]
                    }
                    PixelShader = {
                        MainCode Terrain [[ (v.vTexCoord.x) * (0.75f / vInfo.y) ]]
                        MainCode Arrows [[
                            (1.0f) * (0.95f);
                            (v.vTexCoord.x - vFoWOpacity_Time.y * 7.0f) * (0.25f / v.vScale)
                        ]]
                    }
                    Effect TradeRoute { VertexShader = "Ribbon" PixelShader = "Terrain" }
                    Effect TradeRouteTrade { VertexShader = "Ribbon" PixelShader = "Arrows" }
                "#.into(),
            }],
        };
        assert_eq!(route_strip_parameters(&source), [
            ("half_width", Some(4.5)),
            ("terrain_repeat", Some(0.5)),
            ("speed", Some(7.0)),
            ("arrow_repeat", Some(0.25)),
        ]);
    }
