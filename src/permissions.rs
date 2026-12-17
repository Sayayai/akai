use std::sync::LazyLock;

use mod_api::{
    Host, NodeDefault, PermissionLevel, PermissionNode, PermissionNodes, PermissionValue,
    PermissionValueType, PlayerRef, ServerHost,
};

use crate::config::AkaiConfig;

fn bool_node(name: &str) -> PermissionNode {
    PermissionNode::new(name, PermissionValueType::Boolean)
}

fn int_node(name: &str) -> PermissionNode {
    PermissionNode::new(name, PermissionValueType::Integer)
}

pub static ADMIN: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.admin"));
pub static RELOAD: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.reload"));

// Module 1: QuickShulker
pub static QUICKSHULKER_USE: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.quickshulker.use"));

// Module 2: QuickVillager
pub static QUICKVILLAGER_PICKUP: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.quickvillager.pickup"));
pub static QUICKVILLAGER_PLACE: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.quickvillager.place"));
pub static QUICKVILLAGER_BYPASS_COOLDOWN: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.quickvillager.bypass_cooldown"));

// Module 3: TPA / Home / Warp / RTP / Back
pub static TPA_USE: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.tpa.use"));
pub static TPAHERE_USE: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.tpahere.use"));
pub static TPACCEPT_USE: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.tpaccept.use"));
pub static TPDENY_USE: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.tpdeny.use"));
pub static TPACANCEL_USE: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.tpacancel.use"));
pub static TPTOGGLE_USE: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.tptoggle.use"));

pub static HOME_TP: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.home.tp"));
pub static HOME_SET: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.home.set"));
pub static HOME_DELETE: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.home.delete"));
pub static HOME_LIST: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.home.list"));
pub static HOME_OTHER: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.home.other"));
pub static HOME_LIMIT: LazyLock<PermissionNode> = LazyLock::new(|| int_node("akai.home.limit"));
pub static HOME_LIMIT_UNLIMITED: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.home.limit.unlimited"));

pub static WARP_TP: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.warp.tp"));
pub static WARP_LIST: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.warp.list"));
pub static WARP_SET: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.warp.set"));
pub static WARP_DELETE_OWN: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.warp.delete.own"));
pub static WARP_DELETE_ANY: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.warp.delete.any"));
pub static WARP_EDIT_OWN: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.warp.edit.own"));
pub static WARP_EDIT_ANY: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.warp.edit.any"));
pub static WARP_LIMIT: LazyLock<PermissionNode> = LazyLock::new(|| int_node("akai.warp.limit"));
pub static WARP_LIMIT_UNLIMITED: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.warp.limit.unlimited"));

pub static RTP_USE: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.rtp.use"));
pub static RTP_WORLD_OTHER: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.rtp.world.other"));
pub static RTP_OTHER: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.rtp.other"));

pub static BACK_USE: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.back.use"));
pub static BACK_PREVIOUS: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.back.previous"));
pub static BACK_DEATH: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.back.death"));

pub static BYPASS_WARMUP: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.bypass.teleport.warmup"));
pub static BYPASS_MOVE_CANCEL: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.bypass.teleport.move_cancel"));
pub static BYPASS_DAMAGE_CANCEL: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.bypass.teleport.damage_cancel"));
pub static BYPASS_CROSS_DIM: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.bypass.teleport.cross_dimension"));
pub static BYPASS_CD_ALL: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.bypass.cooldown.all"));
pub static BYPASS_CD_RTP: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.bypass.cooldown.rtp"));
pub static BYPASS_CD_TPA: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.bypass.cooldown.tpa"));
pub static BYPASS_CD_HOME: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.bypass.cooldown.home"));
pub static BYPASS_CD_WARP: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.bypass.cooldown.warp"));

// Module 4: Servux
pub static SERVUX_STRUCTURES: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.servux.structures"));
pub static SERVUX_ENTITIES: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.servux.entities"));
pub static SERVUX_ENTITIES_PLAYER_INV: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.servux.entities.player_inventory"));
pub static SERVUX_ENTITIES_PLAYER_ENDER: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.servux.entities.player_ender_items"));
pub static SERVUX_HUD: LazyLock<PermissionNode> = LazyLock::new(|| bool_node("akai.servux.hud"));
pub static SERVUX_HUD_SEED: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.servux.hud.seed"));
pub static SERVUX_HUD_WEATHER: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.servux.hud.weather"));
pub static SERVUX_HUD_LOGGER: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.servux.hud.logger"));
pub static SERVUX_LITEMATICS: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.servux.litematics"));
pub static SERVUX_LITEMATICS_PASTE: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.servux.litematics.paste"));
pub static SERVUX_TWEAKS: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.servux.tweaks"));

// Module 5: Syncmatica
pub static SYNCMATICA_UPLOAD: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.syncmatica.upload"));
pub static SYNCMATICA_DELETE_ANY: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.syncmatica.delete.any"));
pub static SYNCMATICA_MODIFY_ANY: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.syncmatica.modify.any"));
pub static SYNCMATICA_BYPASS_QUOTA: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.syncmatica.bypass_quota"));

// Module 6: NetworksExpansion
pub static NETWORKS_USE: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.networks.use"));
pub static NETWORKS_ADMIN: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.networks.admin"));
pub static NETWORKS_GIVE: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.networks.give"));
pub static NETWORKS_DEBUG: LazyLock<PermissionNode> =
    LazyLock::new(|| bool_node("akai.networks.debug"));

pub fn gather_nodes(nodes: &mut dyn PermissionNodes, cfg: &AkaiConfig) {
    let bypass_default = if cfg.teleport_common.ops_bypass_rules {
        NodeDefault::Level(PermissionLevel::Gamemasters)
    } else {
        NodeDefault::Nobody
    };
    let warp_create_default = if cfg.warp.allow_player_create {
        NodeDefault::Level(PermissionLevel::All)
    } else {
        NodeDefault::Level(PermissionLevel::Gamemasters)
    };

    let entries: &[(&LazyLock<PermissionNode>, NodeDefault)] = &[
        (&ADMIN, NodeDefault::Level(PermissionLevel::Gamemasters)),
        (&RELOAD, NodeDefault::Level(PermissionLevel::Gamemasters)),
        (&QUICKSHULKER_USE, NodeDefault::Level(PermissionLevel::All)),
        (
            &QUICKVILLAGER_PICKUP,
            NodeDefault::Level(PermissionLevel::All),
        ),
        (
            &QUICKVILLAGER_PLACE,
            NodeDefault::Level(PermissionLevel::All),
        ),
        (&QUICKVILLAGER_BYPASS_COOLDOWN, NodeDefault::Level(PermissionLevel::Gamemasters)),
        (&TPA_USE, NodeDefault::Level(PermissionLevel::All)),
        (&TPAHERE_USE, NodeDefault::Level(PermissionLevel::All)),
        (&TPACCEPT_USE, NodeDefault::Level(PermissionLevel::All)),
        (&TPDENY_USE, NodeDefault::Level(PermissionLevel::All)),
        (&TPACANCEL_USE, NodeDefault::Level(PermissionLevel::All)),
        (&TPTOGGLE_USE, NodeDefault::Level(PermissionLevel::All)),
        (&HOME_TP, NodeDefault::Level(PermissionLevel::All)),
        (&HOME_SET, NodeDefault::Level(PermissionLevel::All)),
        (&HOME_DELETE, NodeDefault::Level(PermissionLevel::All)),
        (&HOME_LIST, NodeDefault::Level(PermissionLevel::All)),
        (
            &HOME_OTHER,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (
            &HOME_LIMIT,
            NodeDefault::Value(PermissionValue::Integer(
                i64::try_from(cfg.home.max_homes).unwrap_or(i64::MAX),
            )),
        ),
        (
            &HOME_LIMIT_UNLIMITED,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (&WARP_TP, NodeDefault::Level(PermissionLevel::All)),
        (&WARP_LIST, NodeDefault::Level(PermissionLevel::All)),
        (&WARP_SET, warp_create_default),
        (&WARP_DELETE_OWN, NodeDefault::Level(PermissionLevel::All)),
        (
            &WARP_DELETE_ANY,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (&WARP_EDIT_OWN, NodeDefault::Level(PermissionLevel::All)),
        (
            &WARP_EDIT_ANY,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (
            &WARP_LIMIT,
            NodeDefault::Value(PermissionValue::Integer(
                i64::try_from(cfg.warp.max_warps_per_player).unwrap_or(i64::MAX),
            )),
        ),
        (
            &WARP_LIMIT_UNLIMITED,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (&RTP_USE, NodeDefault::Level(PermissionLevel::All)),
        (&RTP_WORLD_OTHER, NodeDefault::Level(PermissionLevel::All)),
        (
            &RTP_OTHER,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (&BACK_USE, NodeDefault::Level(PermissionLevel::All)),
        (&BACK_PREVIOUS, NodeDefault::Level(PermissionLevel::All)),
        (&BACK_DEATH, NodeDefault::Level(PermissionLevel::All)),
        (&BYPASS_WARMUP, bypass_default.clone()),
        (&BYPASS_MOVE_CANCEL, bypass_default.clone()),
        (&BYPASS_DAMAGE_CANCEL, bypass_default.clone()),
        (&BYPASS_CROSS_DIM, bypass_default.clone()),
        (&BYPASS_CD_ALL, bypass_default.clone()),
        (&BYPASS_CD_RTP, bypass_default.clone()),
        (&BYPASS_CD_TPA, bypass_default.clone()),
        (&BYPASS_CD_HOME, bypass_default.clone()),
        (&BYPASS_CD_WARP, bypass_default),
        (&SERVUX_STRUCTURES, NodeDefault::Level(PermissionLevel::All)),
        (&SERVUX_ENTITIES, NodeDefault::Level(PermissionLevel::All)),
        (
            &SERVUX_ENTITIES_PLAYER_INV,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (
            &SERVUX_ENTITIES_PLAYER_ENDER,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (&SERVUX_HUD, NodeDefault::Level(PermissionLevel::All)),
        (
            &SERVUX_HUD_SEED,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (
            &SERVUX_HUD_WEATHER,
            NodeDefault::Level(PermissionLevel::All),
        ),
        (&SERVUX_HUD_LOGGER, NodeDefault::Level(PermissionLevel::All)),
        (&SERVUX_LITEMATICS, NodeDefault::Level(PermissionLevel::All)),
        (
            &SERVUX_LITEMATICS_PASTE,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (&SERVUX_TWEAKS, NodeDefault::Level(PermissionLevel::All)),
        (&SYNCMATICA_UPLOAD, NodeDefault::Level(PermissionLevel::All)),
        (
            &SYNCMATICA_DELETE_ANY,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (
            &SYNCMATICA_MODIFY_ANY,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (
            &SYNCMATICA_BYPASS_QUOTA,
            NodeDefault::Level(PermissionLevel::Gamemasters),
        ),
        (&NETWORKS_USE, NodeDefault::Level(PermissionLevel::All)),
        (&NETWORKS_ADMIN, NodeDefault::Level(PermissionLevel::Gamemasters)),
        (&NETWORKS_GIVE, NodeDefault::Level(PermissionLevel::Gamemasters)),
        (&NETWORKS_DEBUG, NodeDefault::Level(PermissionLevel::Gamemasters)),
    ];

    for (node, default) in entries {
        if let Err(err) = nodes.add((**node).clone(), default.clone()) {
            log::warn!("failed to declare permission node {}: {err}", node.name);
        }
    }
}

/// Fail-closed Boolean permission check via Horizon's permission service.
pub fn has_perm(host: &mut dyn ServerHost, player: PlayerRef, node: &PermissionNode) -> bool {
    player.permission_bool(host, node).unwrap_or(false)
}

pub fn int_perm(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    node: &PermissionNode,
    fallback: i64,
) -> i64 {
    match host.permission_query(node, player.uuid(), &[]) {
        Ok(PermissionValue::Integer(v)) => v,
        _ => fallback,
    }
}

pub fn is_op(host: &dyn Host, player: PlayerRef, min_level: u8) -> bool {
    player.permission_level(host).unwrap_or(0) >= min_level
}
