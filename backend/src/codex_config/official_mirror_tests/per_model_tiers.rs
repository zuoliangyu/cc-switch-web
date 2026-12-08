//! 模型列表逐行 Fast / Lite 与旧版卡上「保留官方 Fast 档」的目录生成与反向还原
//! （上游 e8bfa2ab、166d6e81、2ef23b3f）。
use super::*;

#[test]
fn absent_or_invalid_route_speed_tiers_are_explicitly_disabled() {
    with_official_models(official_gpt_rows(), || {
        for value in [None, Some(json!(null)), Some(json!("true")), Some(json!(1))] {
            let mut route = json!({"modelCatalog": {"models": [{"model": "gpt-6-sol"}]}});
            if let Some(value) = value {
                route["modelCatalog"]["officialSpeedTiers"] = value;
            }
            let member = json!({"modelCatalog": {"officialSpeedTiers": true, "models": [{"model": "gpt-5.5", "fast": true}]}});
            let direct = codex_model_catalog_from_settings(
                &route,
                "",
                CodexCatalogToolProfile::NativeResponses,
            )
            .unwrap()
            .unwrap();
            let stack = plan_codex_stack_catalog(
                CodexStackRoute::ThirdParty(CodexCatalogRow {
                    settings: &route,
                    config_text: "",
                    profile: CodexCatalogToolProfile::NativeResponses,
                }),
                &[CodexStackCatalogMember {
                    key: "relay",
                    provider_name: "Relay",
                    row: CodexCatalogRow {
                        settings: &member,
                        config_text: "",
                        profile: CodexCatalogToolProfile::NativeResponses,
                    },
                }],
                false,
            )
            .unwrap();
            assert_eq!(
                stack["models"][1]["additional_speed_tiers"],
                json!(["fast"])
            );
            for mut catalog in [direct, stack] {
                assert_eq!(catalog["cc_switch_official_speed_tiers"], false);
                // Legacy row inference must not override the route's explicit default.
                catalog["models"][0]["additional_speed_tiers"] = json!(["fast"]);
                let restored =
                    build_simplified_catalog_from_texts("", &catalog.to_string()).unwrap();
                assert!(restored.get("officialSpeedTiers").is_none());
                assert_eq!(restored["models"].as_array().unwrap().len(), 1);
            }
        }
        let official = plan_codex_stack_catalog(
            CodexStackRoute::Official {
                native: official_gpt_rows(),
                config_text: "",
            },
            &[],
            false,
        )
        .unwrap();
        assert!(official.get("cc_switch_official_speed_tiers").is_none());
    });
}

#[test]
fn provider_speed_tiers_recover_across_direct_and_stack_catalogs() {
    with_official_models(official_gpt_rows(), || {
        for (route_fast, member_fast) in [(true, false), (false, true)] {
            let route = json!({"modelCatalog": {"officialSpeedTiers": route_fast, "models": [{"model": "gpt-6-sol", "fast": false}]}});
            let member = json!({"modelCatalog": {"officialSpeedTiers": member_fast, "models": [{"model": "gpt-5.5", "fast": true}]}});
            let stack = plan_codex_stack_catalog(
                CodexStackRoute::ThirdParty(CodexCatalogRow {
                    settings: &route,
                    config_text: "",
                    profile: CodexCatalogToolProfile::NativeResponses,
                }),
                &[CodexStackCatalogMember {
                    key: "relay",
                    provider_name: "Relay",
                    row: CodexCatalogRow {
                        settings: &member,
                        config_text: "",
                        profile: CodexCatalogToolProfile::NativeResponses,
                    },
                }],
                false,
            )
            .unwrap();
            let direct = codex_model_catalog_from_settings(
                &route,
                "",
                CodexCatalogToolProfile::NativeResponses,
            )
            .unwrap()
            .unwrap();
            for catalog in [direct, stack] {
                assert_eq!(catalog["cc_switch_official_speed_tiers"], route_fast);
                let mut restored =
                    build_simplified_catalog_from_texts("", &catalog.to_string()).unwrap();
                assert_eq!(
                    restored
                        .get("officialSpeedTiers")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    route_fast
                );
                assert_eq!(restored["models"].as_array().unwrap().len(), 1);
                assert_eq!(restored["models"][0]["fast"], false);
                restored["models"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("fast");
                let regenerated = codex_model_catalog_from_settings(
                    &json!({"modelCatalog": restored}),
                    "",
                    CodexCatalogToolProfile::NativeResponses,
                )
                .unwrap()
                .unwrap();
                assert_eq!(
                    regenerated["models"][0]["additional_speed_tiers"],
                    if route_fast {
                        json!(["fast"])
                    } else {
                        json!([])
                    }
                );
            }
        }
        let old = codex_model_catalog_from_settings(
            &json!({"modelCatalog": {"officialSpeedTiers":true,"models":[{"model":"gpt-6-sol"}]}}),
            "",
            CodexCatalogToolProfile::NativeResponses,
        )
        .unwrap()
        .unwrap();
        let mut legacy = old.clone();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("cc_switch_official_speed_tiers");
        assert_eq!(
            build_simplified_catalog_from_texts("", &legacy.to_string()).unwrap()
                ["officialSpeedTiers"],
            true
        );
        let mut explicit_off = old;
        explicit_off["cc_switch_official_speed_tiers"] = json!(false);
        assert!(
            build_simplified_catalog_from_texts("", &explicit_off.to_string())
                .unwrap()
                .get("officialSpeedTiers")
                .is_none()
        );
        let overridden = codex_model_catalog_from_settings(
            &json!({"modelCatalog": {"models":[{"model":"gpt-6-sol","fast":true},{"model":"gpt-5.5"}]}}),
            "",
            CodexCatalogToolProfile::NativeResponses,
        )
        .unwrap()
        .unwrap();
        let restored = build_simplified_catalog_from_texts("", &overridden.to_string()).unwrap();
        assert!(restored.get("officialSpeedTiers").is_none());
        let regenerated = codex_model_catalog_from_settings(
            &json!({"modelCatalog": restored}),
            "",
            CodexCatalogToolProfile::NativeResponses,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            regenerated["models"][1]["additional_speed_tiers"],
            json!([])
        );
    });
}

#[test]
fn explicit_fast_and_lite_are_per_model_in_native_catalog() {
    let models = catalog_for(
        json!([
            { "model": "first", "fast": true, "lite": true },
            { "model": "second", "fast": false, "lite": false }
        ]),
        "",
        CodexCatalogToolProfile::NativeResponses,
    );
    assert_eq!(models[0]["use_responses_lite"], true);
    assert_eq!(models[0]["additional_speed_tiers"], json!(["fast"]));
    assert_eq!(models[0]["service_tiers"][0]["id"], "priority");
    assert_eq!(models[1]["use_responses_lite"], false);
    assert_eq!(models[1]["additional_speed_tiers"], json!([]));
}

#[test]
fn per_model_lite_round_trips_through_the_live_catalog() {
    let models = catalog_for(
        json!([
            { "model": "enabled", "fast": true, "lite": true },
            { "model": "disabled", "fast": false, "lite": false },
            { "model": "unset" }
        ]),
        "",
        CodexCatalogToolProfile::NativeResponses,
    );
    assert_eq!(models[0]["use_responses_lite"], true);
    assert_eq!(models[1]["cc_switch_lite"], false);
    assert!(models[2].get("cc_switch_lite").is_none());
    let restored =
        build_simplified_catalog_from_texts("", &json!({"models": models}).to_string()).unwrap();
    assert_eq!(restored["models"][0]["lite"], true);
    assert_eq!(restored["models"][1]["lite"], false);
    assert_eq!(restored["models"][1]["fast"], false);
    assert!(restored["models"][2].get("lite").is_none());
}

/// 打开 Fast 的官方 GPT 行照搬官方的速度档（同卡上的「保留官方 Fast 档」），其余行才用
/// 最小的 `priority` 声明。
#[test]
fn per_model_fast_reuses_official_tiers_for_official_models() {
    with_official_models(official_gpt_rows(), || {
        let official = official_gpt_rows();
        let models = catalog_for(
            json!([
                { "model": "gpt-6-sol", "fast": true },
                { "model": "glm-5", "fast": true }
            ]),
            "",
            CodexCatalogToolProfile::NativeResponses,
        );
        let sol = official
            .iter()
            .find(|row| row["slug"] == "gpt-6-sol")
            .unwrap();
        assert_eq!(models[0]["service_tiers"], sol["service_tiers"]);
        assert_eq!(
            models[0]["additional_speed_tiers"],
            sol["additional_speed_tiers"]
        );
        assert_eq!(models[1]["service_tiers"][0]["id"], "priority");
        assert_eq!(models[1]["additional_speed_tiers"], json!(["fast"]));
    });
}

#[test]
fn per_model_tiers_work_in_stack_and_not_converted_profiles() {
    let settings = json!({ "modelCatalog": { "models": [{ "model": "example", "fast": true, "lite": true }] } });
    let native = codex_stack_third_party_rows(&CodexCatalogRow {
        settings: &settings,
        config_text: "",
        profile: CodexCatalogToolProfile::NativeResponses,
    })
    .unwrap();
    assert_eq!(native[0]["use_responses_lite"], true);
    assert_eq!(native[0]["additional_speed_tiers"], json!(["fast"]));
    for profile in [
        CodexCatalogToolProfile::ProxyChat,
        CodexCatalogToolProfile::Anthropic,
    ] {
        let rows = codex_stack_third_party_rows(&CodexCatalogRow {
            settings: &settings,
            config_text: "",
            profile,
        })
        .unwrap();
        assert_ne!(rows[0]["use_responses_lite"], true);
        assert_ne!(rows[0]["additional_speed_tiers"], json!(["fast"]));
    }
}

#[test]
fn direct_and_stacked_tier_defaults_and_overrides_follow_existing_contract() {
    with_official_models(official_gpt_rows(), || {
        let settings = json!({"modelCatalog": {"officialSpeedTiers": true, "models": [
            {"model": "gpt-6-sol"},
            {"model": "example/model", "fast": true, "lite": true},
            {"model": "gpt-5.5", "fast": false, "lite": false}
        ]}});
        let direct = codex_model_catalog_from_settings(
            &settings,
            "",
            CodexCatalogToolProfile::NativeResponses,
        )
        .unwrap()
        .unwrap();
        let stack = plan_codex_stack_catalog(
            CodexStackRoute::ThirdParty(CodexCatalogRow {
                settings: &settings,
                config_text: "",
                profile: CodexCatalogToolProfile::NativeResponses,
            }),
            &[],
            false,
        )
        .unwrap();
        assert_eq!(
            direct["models"][0]["additional_speed_tiers"],
            json!(["fast"])
        );
        assert_eq!(stack["models"][0]["additional_speed_tiers"], json!([]));
        for catalog in [direct, stack] {
            assert_eq!(catalog["models"][0]["use_responses_lite"], false);
            assert_eq!(catalog["models"][1]["use_responses_lite"], true);
            assert_eq!(
                catalog["models"][1]["additional_speed_tiers"],
                json!(["fast"])
            );
            assert_eq!(catalog["models"][2]["use_responses_lite"], false);
            assert_eq!(catalog["models"][2]["additional_speed_tiers"], json!([]));
        }
    });
}

#[test]
fn converted_profiles_preserve_tier_choices_without_enabling_them() {
    with_official_models(official_gpt_rows(), || {
        for profile in [
            CodexCatalogToolProfile::ProxyChat,
            CodexCatalogToolProfile::Anthropic,
            CodexCatalogToolProfile::Copilot,
        ] {
            let settings = json!({"modelCatalog": {"models": [
                {"model": "gpt-6-sol", "fast": true, "lite": true},
                {"model": "custom", "fast": false, "lite": false},
                {"model": "unset"}
            ]}});
            let catalog = codex_model_catalog_from_settings(&settings, "", profile)
                .unwrap()
                .unwrap();
            for (index, value) in [(0, true), (1, false)] {
                assert_eq!(catalog["models"][index]["cc_switch_fast"], value);
                assert_eq!(catalog["models"][index]["cc_switch_lite"], value);
                assert_ne!(catalog["models"][index]["use_responses_lite"], true);
                assert_ne!(
                    catalog["models"][index]["additional_speed_tiers"],
                    json!(["fast"])
                );
            }
            assert!(catalog["models"][2].get("cc_switch_fast").is_none());
            assert!(catalog["models"][2].get("cc_switch_lite").is_none());
            let restored = build_simplified_catalog_from_texts("", &catalog.to_string()).unwrap();
            assert_eq!(restored["models"][0]["fast"], true);
            assert_eq!(restored["models"][0]["lite"], true);
            assert_eq!(restored["models"][1]["fast"], false);
            assert_eq!(restored["models"][1]["lite"], false);
            assert!(restored["models"][2].get("fast").is_none());
            assert!(restored["models"][2].get("lite").is_none());
        }
    });
}

#[test]
fn recovered_catalog_preserves_enabled_per_model_tiers() {
    let models = catalog_for(
        json!([{ "model": "custom", "fast": true, "lite": true }]),
        "",
        CodexCatalogToolProfile::NativeResponses,
    );
    let restored =
        build_simplified_catalog_from_texts("", &json!({"models": models}).to_string()).unwrap();
    assert_eq!(restored["models"][0]["fast"], true);
    assert_eq!(restored["models"][0]["lite"], true);
}
