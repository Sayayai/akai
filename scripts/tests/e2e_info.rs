//! Module E2E: Info / Tab HUD (`info/` Carpet-style TPS, MSPT, 8-category mobcaps, colors & toggles).

use akai::config::InfoConfig;
use akai::modules::info::tab_hud::{
    MobCapSlot, build_mobcaps, build_tab_footer, build_tab_header, mobcap_category_color,
    mobcap_current_color, mspt_color, tps_color,
};
use mod_api::SpawnLimits;

#[test]
fn tab_hud_carpet_layout_multiplayer_scaling_and_colors() {
    let cfg = InfoConfig::default();
    assert_eq!(build_tab_header(&cfg).plain(), "");

    // Multi-player chunk scaling (3289 spawnable chunks -> matches real Carpet Tab screenshot)
    let counts = [1402, 398, 103, 18, 41, 44, 40, 0];
    let caps = build_mobcaps(&counts, 3289, &SpawnLimits::VANILLA);
    assert_eq!(caps.slots[0], MobCapSlot { current: 1402, cap: 796 });
    assert_eq!(caps.slots[1], MobCapSlot { current: 398, cap: 113 });
    assert_eq!(caps.slots[2], MobCapSlot { current: 103, cap: 170 });
    assert_eq!(caps.slots[3], MobCapSlot { current: 18, cap: 56 });
    assert_eq!(caps.slots[4], MobCapSlot { current: 41, cap: 56 });
    assert_eq!(caps.slots[5], MobCapSlot { current: 44, cap: 56 });
    assert_eq!(caps.slots[6], MobCapSlot { current: 40, cap: 227 });
    assert_eq!(caps.slots[7], MobCapSlot { current: 0, cap: -11 });

    let footer = build_tab_footer(&cfg, 20.0, 24.7, Some(&caps), 11, "zh_cn");
    assert_eq!(
        footer.plain(),
        "TPS: 20.0 MSPT: 24.7\n1402/796,398/113,103/170,18/56,41/56,44/56,40/227,-/-11"
    );

    // Health & heatmap color thresholds
    assert_eq!(tps_color(20.0), "green");
    assert_eq!(tps_color(17.5), "yellow");
    assert_eq!(tps_color(11.0), "red");
    assert_eq!(mspt_color(24.7), "green");
    assert_eq!(mspt_color(45.0), "yellow");
    assert_eq!(mspt_color(60.0), "red");
    assert_eq!(mobcap_current_color(75, 70), "light_purple");
    assert_eq!(mobcap_current_color(60, 70), "red");
    assert_eq!(mobcap_current_color(48, 70), "yellow");
    assert_eq!(mobcap_current_color(10, 70), "green");
    assert_eq!(mobcap_category_color(0), "dark_red");
    assert_eq!(mobcap_category_color(1), "green");
    assert_eq!(mobcap_category_color(6), "aqua");
}

#[test]
fn tab_hud_toggles_and_client_localized_online_line() {
    let mut custom = InfoConfig::default();
    custom.header = "Akai Server".to_string();
    custom.show_tps_mspt = false;
    custom.show_mobcaps = false;
    custom.show_online_count = true;

    assert_eq!(build_tab_header(&custom).plain(), "Akai Server");
    assert_eq!(
        build_tab_footer(&custom, 20.0, 5.0, None, 4, "zh_cn").plain(),
        "在线玩家: 4"
    );
    assert_eq!(
        build_tab_footer(&custom, 20.0, 5.0, None, 4, "en_us").plain(),
        "Online: 4"
    );

    // All lines disabled -> empty footer
    custom.show_online_count = false;
    assert_eq!(build_tab_footer(&custom, 20.0, 5.0, None, 4, "zh_cn").plain(), "");
}
