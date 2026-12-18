use serde::{Deserialize, Serialize};

use super::types::{
    BlockCoord, Facing, FilterMode, ItemKey, MatchOption, NetworkMachineData, NodeType,
    StoredItemStack, TransferDirection, WorkMode,
};

/// All 18+ Networks & NetworksExpansion tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    NetworkProbe,
    NetworkCrayon,
    NetworkConfigurator,
    NetworkWirelessConfigurator,
    /// Tiers 1..=4 (1: 150 blocks, 2: 500 blocks, 3: same-dim unlimited, 4: cross-dim unlimited).
    NetworkRemote {
        tier: u8,
    },
    NetworkRake,
    NetworkAdminDebugger,
    CargoNodeQuickTool,
    DueMachineConfigurator,
    ItemFramePasteStick,
    ItemMover,
    NetworksInfoTool,
    StatusViewer,
    ChainBrush,
    ChainConfigurator,
    ChannelConfigurator,
    ContainerFiller,
    CollectRune,
}

impl ToolKind {
    pub fn from_item_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_uppercase().as_str() {
            "NTW_PROBE" | "NETWORK_PROBE" => Some(Self::NetworkProbe),
            "NTW_CRAYON" | "NETWORK_CRAYON" => Some(Self::NetworkCrayon),
            "NTW_CONFIGURATOR" | "NETWORK_CONFIGURATOR" => Some(Self::NetworkConfigurator),
            "NTW_WIRELESS_CONFIGURATOR" | "NETWORK_WIRELESS_CONFIGURATOR" => {
                Some(Self::NetworkWirelessConfigurator)
            }
            "NTW_REMOTE" | "NTW_REMOTE_1" | "NETWORK_REMOTE" => {
                Some(Self::NetworkRemote { tier: 1 })
            }
            "NTW_REMOTE_2" | "NTW_REMOTE_ADVANCED" | "NTW_REMOTE_EMPOWERED" => Some(Self::NetworkRemote { tier: 2 }),
            "NTW_REMOTE_3" | "NTW_REMOTE_PRISTINE" | "NTW_REMOTE_ULTIMATE" => Some(Self::NetworkRemote { tier: 3 }),
            "NTW_REMOTE_4" | "NTW_REMOTE_ULTIMATE_CROSS_DIM" | "NTW_EXPANSION_REMOTE_4" => {
                Some(Self::NetworkRemote { tier: 4 })
            }
            "NTW_RAKE" | "NTW_RAKE_1" | "NTW_RAKE_2" | "NTW_RAKE_3" | "NETWORK_RAKE" => Some(Self::NetworkRake),
            "NTW_ADMIN_DEBUGGER" | "NTW_DEBUG_STICK" | "NETWORK_ADMIN_DEBUGGER" => Some(Self::NetworkAdminDebugger),
            "NTW_EXPANSION_CARGO_NODE_QUICK_TOOL" | "CARGO_NODE_QUICK_TOOL" => {
                Some(Self::CargoNodeQuickTool)
            }
            "NTW_EXPANSION_DUE_MACHINE_CONFIGURATOR" | "DUE_MACHINE_CONFIGURATOR" => {
                Some(Self::DueMachineConfigurator)
            }
            "NTW_EXPANSION_ITEM_FRAME_PASTE_STICK" | "ITEM_FRAME_PASTE_STICK" => {
                Some(Self::ItemFramePasteStick)
            }
            "NTW_EXPANSION_ITEM_MOVER" | "ITEM_MOVER" => Some(Self::ItemMover),
            "NTW_EXPANSION_INFO_TOOL" | "NETWORKS_INFO_TOOL" => Some(Self::NetworksInfoTool),
            "NTW_EXPANSION_STATUS_VIEWER" | "STATUS_VIEWER" => Some(Self::StatusViewer),
            "NTW_EXPANSION_CHAIN_BRUSH" | "CHAIN_BRUSH" => Some(Self::ChainBrush),
            "NTW_EXPANSION_CHAIN_CONFIGURATOR" | "CHAIN_CONFIGURATOR" => {
                Some(Self::ChainConfigurator)
            }
            "NTW_EXPANSION_CHANNEL_CONFIGURATOR"
            | "NTW_EXPANSION_ENDER_CHANNEL_CONTROLLER"
            | "CHANNEL_CONFIGURATOR" => Some(Self::ChannelConfigurator),
            "NTW_EXPANSION_CONTAINER_FILLER" | "CONTAINER_FILLER" => Some(Self::ContainerFiller),
            "NTW_EXPANSION_COLLECT_RUNE" | "NTW_EXPANSION_RUNE_COLLECT" | "COLLECT_RUNE" => Some(Self::CollectRune),
            _ => None,
        }
    }

    pub fn item_id(self) -> &'static str {
        match self {
            Self::NetworkProbe => "NTW_PROBE",
            Self::NetworkCrayon => "NTW_CRAYON",
            Self::NetworkConfigurator => "NTW_CONFIGURATOR",
            Self::NetworkWirelessConfigurator => "NTW_WIRELESS_CONFIGURATOR",
            Self::NetworkRemote { tier: 1 } => "NTW_REMOTE",
            Self::NetworkRemote { tier: 2 } => "NTW_REMOTE_2",
            Self::NetworkRemote { tier: 3 } => "NTW_REMOTE_3",
            Self::NetworkRemote { tier: _ } => "NTW_REMOTE_4",
            Self::NetworkRake => "NTW_RAKE",
            Self::NetworkAdminDebugger => "NTW_ADMIN_DEBUGGER",
            Self::CargoNodeQuickTool => "NTW_EXPANSION_CARGO_NODE_QUICK_TOOL",
            Self::DueMachineConfigurator => "NTW_EXPANSION_DUE_MACHINE_CONFIGURATOR",
            Self::ItemFramePasteStick => "NTW_EXPANSION_ITEM_FRAME_PASTE_STICK",
            Self::ItemMover => "NTW_EXPANSION_ITEM_MOVER",
            Self::NetworksInfoTool => "NTW_EXPANSION_INFO_TOOL",
            Self::StatusViewer => "NTW_EXPANSION_STATUS_VIEWER",
            Self::ChainBrush => "NTW_EXPANSION_CHAIN_BRUSH",
            Self::ChainConfigurator => "NTW_EXPANSION_CHAIN_CONFIGURATOR",
            Self::ChannelConfigurator => "NTW_EXPANSION_CHANNEL_CONFIGURATOR",
            Self::ContainerFiller => "NTW_EXPANSION_CONTAINER_FILLER",
            Self::CollectRune => "NTW_EXPANSION_COLLECT_RUNE",
        }
    }

    /// Returns `(max_range_blocks, allows_cross_dimension)` for `NetworkRemote`.
    pub fn remote_limits(tier: u8) -> (Option<i64>, bool) {
        match tier {
            1 => (Some(150), false),
            2 => (Some(500), false),
            3 => (None, false),
            _ => (None, true),
        }
    }
}

// ---------------------------------------------------------------------------
// Persistent Tool State (stored in item `custom_data` as JSON)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfiguratorClipboard {
    pub facing: Facing,
    pub filter_mode: FilterMode,
    pub match_option: MatchOption,
    pub transport_mode: TransferDirection,
    pub template_items: Vec<Option<ItemKey>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CargoQuickClipboard {
    pub transport_mode: TransferDirection,
    pub filter_mode: FilterMode,
    pub match_option: MatchOption,
    pub max_distance: i32,
    pub custom_amount: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DueMachineClipboard {
    pub tick_interval: u32,
    pub work_mode: WorkMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ToolData {
    None,
    Configurator(ConfiguratorClipboard),
    WirelessPending {
        transmitter: BlockCoord,
    },
    RemoteBinding {
        grid_coord: BlockCoord,
        controller_coord: Option<BlockCoord>,
    },
    CargoQuick(CargoQuickClipboard),
    DueMachine(DueMachineClipboard),
    ItemFrameTemplate {
        template: ItemKey,
    },
    ItemMoverBuffer {
        stored: Option<StoredItemStack>,
    },
    ChainSelection {
        targets: Vec<BlockCoord>,
    },
    ChannelClipboard {
        channel_id: String,
    },
    ContainerFiller {
        template: ItemKey,
        fill_amount: i32,
    },
    CollectRune {
        controller: BlockCoord,
        enabled: bool,
    },
}

impl Default for ToolData {
    fn default() -> Self {
        Self::None
    }
}

// ---------------------------------------------------------------------------
// Interaction Context & Result
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkStatsSummary {
    pub controller: BlockCoord,
    pub node_count: usize,
    pub max_nodes: usize,
    pub power_stored: i64,
    pub power_capacity: i64,
    pub stored_item_types: usize,
    pub quantum_count: usize,
    pub drawer_count: usize,
    pub drive_count: usize,
    pub highlight_enabled: bool,
}

#[derive(Clone, Debug)]
pub struct ToolInteractionContext {
    pub player_uuid: u128,
    pub player_pos: BlockCoord,
    pub sneaking: bool,
    pub is_op: bool,
    /// Target block coordinate if the player clicked a block.
    pub target_coord: Option<BlockCoord>,
    /// Target machine state if the clicked block is a NetworksExpansion machine.
    pub target_machine: Option<NetworkMachineData>,
    /// Summary of the network connected to `target_machine` (if any).
    pub network_stats: Option<NetworkStatsSummary>,
    /// Optional item held in offhand or inside an item frame / container target.
    pub secondary_item: Option<StoredItemStack>,
    /// Optional status string reported by the target machine (for `StatusViewer`).
    pub machine_status: Option<String>,
}

impl ToolInteractionContext {
    pub fn new(player_uuid: u128, player_pos: BlockCoord) -> Self {
        Self {
            player_uuid,
            player_pos,
            sneaking: false,
            is_op: false,
            target_coord: None,
            target_machine: None,
            network_stats: None,
            secondary_item: None,
            machine_status: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolMessage {
    pub i18n_key: &'static str,
    pub args: Vec<(String, String)>,
}

impl ToolMessage {
    pub fn new(i18n_key: &'static str) -> Self {
        Self {
            i18n_key,
            args: Vec::new(),
        }
    }

    pub fn with_arg(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        self.args.push((k.into(), v.into()));
        self
    }
}

#[derive(Clone, Debug)]
pub enum ToolEffect {
    ToggleParticleHighlight {
        controller: BlockCoord,
        enabled: bool,
    },
    UpdateMachine {
        coord: BlockCoord,
        updated: Box<NetworkMachineData>,
    },
    BindWireless {
        transmitter: BlockCoord,
        receiver: BlockCoord,
    },
    OpenRemoteGrid {
        grid_coord: BlockCoord,
        controller_coord: Option<BlockCoord>,
    },
    HarvestNetworkBlock {
        coord: BlockCoord,
        item_id: String,
        preserved_data: serde_json::Value,
    },
    PasteItemFrameTemplate {
        target_coord: BlockCoord,
        template: ItemKey,
    },
    ExtractFromStorage {
        coord: BlockCoord,
        stack: StoredItemStack,
    },
    DepositToStorage {
        coord: BlockCoord,
        stack: StoredItemStack,
    },
    BindChainTargets {
        machine_coord: BlockCoord,
        targets: Vec<BlockCoord>,
    },
    SetEnderDriveChannel {
        coord: BlockCoord,
        channel_id: String,
    },
    FillContainerFromNetwork {
        controller: BlockCoord,
        container_coord: BlockCoord,
        template: ItemKey,
        amount: i32,
    },
    BindCollectRune {
        player_uuid: u128,
        controller: BlockCoord,
        enabled: bool,
    },
}

#[derive(Clone, Debug, Default)]
pub struct ToolResult {
    pub success: bool,
    pub messages: Vec<ToolMessage>,
    pub updated_tool_data: Option<ToolData>,
    pub effects: Vec<ToolEffect>,
}

impl ToolResult {
    fn ok(msg: ToolMessage) -> Self {
        Self {
            success: true,
            messages: vec![msg],
            updated_tool_data: None,
            effects: Vec::new(),
        }
    }

    fn err(msg: ToolMessage) -> Self {
        Self {
            success: false,
            messages: vec![msg],
            updated_tool_data: None,
            effects: Vec::new(),
        }
    }

    fn with_data(mut self, data: ToolData) -> Self {
        self.updated_tool_data = Some(data);
        self
    }

    fn with_effect(mut self, effect: ToolEffect) -> Self {
        self.effects.push(effect);
        self
    }
}

// ---------------------------------------------------------------------------
// Unified Pure-Logic Tool Dispatcher
// ---------------------------------------------------------------------------

pub fn handle_tool_use(
    tool: ToolKind,
    current_data: &ToolData,
    ctx: &ToolInteractionContext,
) -> ToolResult {
    match tool {
        ToolKind::NetworkProbe => handle_probe(ctx),
        ToolKind::NetworkCrayon => handle_crayon(ctx),
        ToolKind::NetworkConfigurator => handle_configurator(current_data, ctx),
        ToolKind::NetworkWirelessConfigurator => handle_wireless_configurator(current_data, ctx),
        ToolKind::NetworkRemote { tier } => handle_remote(tier, current_data, ctx),
        ToolKind::NetworkRake => handle_rake(ctx),
        ToolKind::NetworkAdminDebugger => handle_admin_debugger(ctx),
        ToolKind::CargoNodeQuickTool => handle_cargo_quick_tool(current_data, ctx),
        ToolKind::DueMachineConfigurator => handle_due_configurator(current_data, ctx),
        ToolKind::ItemFramePasteStick => handle_item_frame_paste_stick(current_data, ctx),
        ToolKind::ItemMover => handle_item_mover(current_data, ctx),
        ToolKind::NetworksInfoTool => handle_info_tool(ctx),
        ToolKind::StatusViewer => handle_status_viewer(ctx),
        ToolKind::ChainBrush => handle_chain_brush(current_data, ctx),
        ToolKind::ChainConfigurator => handle_chain_configurator(current_data, ctx),
        ToolKind::ChannelConfigurator => handle_channel_configurator(current_data, ctx),
        ToolKind::ContainerFiller => handle_container_filler(current_data, ctx),
        ToolKind::CollectRune => handle_collect_rune(current_data, ctx),
    }
}

fn handle_probe(ctx: &ToolInteractionContext) -> ToolResult {
    let Some(stats) = &ctx.network_stats else {
        return ToolResult::err(ToolMessage::new("networks.error.no_network_connected"));
    };
    ToolResult::ok(
        ToolMessage::new("networks.tool.probe_report")
            .with_arg("coord", stats.controller.key_string())
            .with_arg("nodes", stats.node_count.to_string())
            .with_arg("max_nodes", stats.max_nodes.to_string())
            .with_arg("power", stats.power_stored.to_string())
            .with_arg("capacity", stats.power_capacity.to_string())
            .with_arg("types", stats.stored_item_types.to_string()),
    )
}

fn handle_crayon(ctx: &ToolInteractionContext) -> ToolResult {
    let Some(stats) = &ctx.network_stats else {
        return ToolResult::err(ToolMessage::new("networks.error.no_network_connected"));
    };
    let next = !stats.highlight_enabled;
    let key = if next {
        "networks.tool.crayon_enabled"
    } else {
        "networks.tool.crayon_disabled"
    };
    ToolResult::ok(ToolMessage::new(key).with_arg("coord", stats.controller.key_string()))
        .with_effect(ToolEffect::ToggleParticleHighlight {
            controller: stats.controller.clone(),
            enabled: next,
        })
}

fn handle_configurator(current_data: &ToolData, ctx: &ToolInteractionContext) -> ToolResult {
    let Some(machine) = &ctx.target_machine else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    };
    if ctx.sneaking {
        let clip = ConfiguratorClipboard {
            facing: machine.facing,
            filter_mode: machine.filter_mode,
            match_option: machine.match_option,
            transport_mode: machine.transport_mode,
            template_items: machine.template_items.clone(),
        };
        let template_count = clip.template_items.iter().flatten().count();
        return ToolResult::ok(
            ToolMessage::new("networks.tool.configurator_copied")
                .with_arg("coord", machine.coord.key_string())
                .with_arg("facing", clip.facing.as_str())
                .with_arg("templates", template_count.to_string()),
        )
        .with_data(ToolData::Configurator(clip));
    }

    let ToolData::Configurator(clip) = current_data else {
        return ToolResult::err(ToolMessage::new("networks.tool.configurator_empty"));
    };
    let mut updated = machine.clone();
    updated.facing = clip.facing;
    updated.filter_mode = clip.filter_mode;
    updated.match_option = clip.match_option;
    updated.transport_mode = clip.transport_mode;
    updated.template_items = clip.template_items.clone();

    ToolResult::ok(
        ToolMessage::new("networks.tool.configurator_pasted")
            .with_arg("coord", machine.coord.key_string()),
    )
    .with_effect(ToolEffect::UpdateMachine {
        coord: machine.coord.clone(),
        updated: Box::new(updated),
    })
}

fn handle_wireless_configurator(
    current_data: &ToolData,
    ctx: &ToolInteractionContext,
) -> ToolResult {
    let Some(machine) = &ctx.target_machine else {
        return ToolResult::err(ToolMessage::new("networks.tool.wireless_invalid_target"));
    };

    if machine.node_type.is_wireless_transmitter() {
        return ToolResult::ok(
            ToolMessage::new("networks.tool.wireless_transmitter_selected")
                .with_arg("coord", machine.coord.key_string()),
        )
        .with_data(ToolData::WirelessPending {
            transmitter: machine.coord.clone(),
        });
    }

    if machine.node_type == NodeType::WirelessReceiver {
        let ToolData::WirelessPending { transmitter } = current_data else {
            return ToolResult::err(ToolMessage::new("networks.error.tool_not_bound"));
        };
        return ToolResult::ok(
            ToolMessage::new("networks.tool.wireless_bound")
                .with_arg("from", transmitter.key_string())
                .with_arg("to", machine.coord.key_string()),
        )
        .with_data(ToolData::None)
        .with_effect(ToolEffect::BindWireless {
            transmitter: transmitter.clone(),
            receiver: machine.coord.clone(),
        });
    }

    ToolResult::err(ToolMessage::new("networks.tool.wireless_invalid_target"))
}

fn handle_remote(tier: u8, current_data: &ToolData, ctx: &ToolInteractionContext) -> ToolResult {
    // Shift+Right-Click on a Grid binds the remote.
    if ctx.sneaking
        && let Some(machine) = &ctx.target_machine
        && matches!(
            machine.node_type,
            NodeType::Grid | NodeType::VisualGrid | NodeType::HangingGrid
        )
    {
        let controller_coord = ctx.network_stats.as_ref().map(|s| s.controller.clone());
        return ToolResult::ok(
            ToolMessage::new("networks.tool.remote_bound")
                .with_arg("coord", machine.coord.key_string()),
        )
        .with_data(ToolData::RemoteBinding {
            grid_coord: machine.coord.clone(),
            controller_coord,
        });
    }

    let ToolData::RemoteBinding {
        grid_coord,
        controller_coord,
    } = current_data
    else {
        return ToolResult::err(ToolMessage::new("networks.tool.remote_unbound"));
    };

    let (max_range, allows_cross_dim) = ToolKind::remote_limits(tier);
    if ctx.player_pos.dim != grid_coord.dim && !allows_cross_dim {
        return ToolResult::err(ToolMessage::new("networks.tool.remote_wrong_dimension"));
    }
    if let Some(limit) = max_range
        && let Some(dist_sq) = ctx.player_pos.distance_sq(grid_coord)
    {
        let dist = (dist_sq as f64).sqrt().ceil() as i64;
        if dist > limit {
            return ToolResult::err(
                ToolMessage::new("networks.tool.remote_out_of_range")
                    .with_arg("distance", dist.to_string())
                    .with_arg("max_range", limit.to_string()),
            );
        }
    }

    ToolResult::ok(
        ToolMessage::new("networks.tool.remote_opened").with_arg("coord", grid_coord.key_string()),
    )
    .with_effect(ToolEffect::OpenRemoteGrid {
        grid_coord: grid_coord.clone(),
        controller_coord: controller_coord.clone(),
    })
}

fn handle_rake(ctx: &ToolInteractionContext) -> ToolResult {
    let Some(machine) = &ctx.target_machine else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    };
    let preserved = serde_json::to_value(machine).unwrap_or(serde_json::Value::Null);
    ToolResult::ok(
        ToolMessage::new("networks.tool.rake_broken")
            .with_arg("item_id", machine.item_id.clone())
            .with_arg("coord", machine.coord.key_string()),
    )
    .with_effect(ToolEffect::HarvestNetworkBlock {
        coord: machine.coord.clone(),
        item_id: machine.item_id.clone(),
        preserved_data: preserved,
    })
}

fn handle_admin_debugger(ctx: &ToolInteractionContext) -> ToolResult {
    if !ctx.is_op {
        return ToolResult::err(ToolMessage::new("networks.error.no_permission"));
    }
    let Some(machine) = &ctx.target_machine else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    };
    ToolResult::ok(
        ToolMessage::new("networks.tool.admin_debug_report")
            .with_arg("node_type", format!("{:?}", machine.node_type))
            .with_arg("item_id", machine.item_id.clone())
            .with_arg("coord", machine.coord.key_string())
            .with_arg("facing", machine.facing.as_str())
            .with_arg("power", machine.power_stored.to_string())
            .with_arg("capacity", machine.power_capacity.to_string()),
    )
}

fn handle_cargo_quick_tool(current_data: &ToolData, ctx: &ToolInteractionContext) -> ToolResult {
    let Some(machine) = &ctx.target_machine else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    };
    if ctx.sneaking {
        let clip = CargoQuickClipboard {
            transport_mode: machine.transport_mode,
            filter_mode: machine.filter_mode,
            match_option: machine.match_option,
            max_distance: machine.max_distance,
            custom_amount: machine.custom_amount,
        };
        return ToolResult::ok(
            ToolMessage::new("networks.tool.cargo_quick_copied")
                .with_arg("dir", format!("{:?}", clip.transport_mode))
                .with_arg("filter", format!("{:?}", clip.filter_mode)),
        )
        .with_data(ToolData::CargoQuick(clip));
    }

    let ToolData::CargoQuick(clip) = current_data else {
        return ToolResult::err(ToolMessage::new("networks.tool.configurator_empty"));
    };
    let mut updated = machine.clone();
    updated.transport_mode = clip.transport_mode;
    updated.filter_mode = clip.filter_mode;
    updated.match_option = clip.match_option;
    updated.max_distance = clip.max_distance;
    updated.custom_amount = clip.custom_amount;

    ToolResult::ok(
        ToolMessage::new("networks.tool.cargo_quick_pasted")
            .with_arg("coord", machine.coord.key_string()),
    )
    .with_effect(ToolEffect::UpdateMachine {
        coord: machine.coord.clone(),
        updated: Box::new(updated),
    })
}

fn handle_due_configurator(current_data: &ToolData, ctx: &ToolInteractionContext) -> ToolResult {
    let Some(machine) = &ctx.target_machine else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    };
    if ctx.sneaking {
        let clip = DueMachineClipboard {
            tick_interval: machine.tick_interval,
            work_mode: machine.work_mode,
        };
        return ToolResult::ok(
            ToolMessage::new("networks.tool.due_copied")
                .with_arg("interval", clip.tick_interval.to_string())
                .with_arg("mode", format!("{:?}", clip.work_mode)),
        )
        .with_data(ToolData::DueMachine(clip));
    }

    let ToolData::DueMachine(clip) = current_data else {
        return ToolResult::err(ToolMessage::new("networks.tool.configurator_empty"));
    };
    let mut updated = machine.clone();
    updated.tick_interval = clip.tick_interval;
    updated.work_mode = clip.work_mode;
    ToolResult::ok(
        ToolMessage::new("networks.tool.due_pasted").with_arg("coord", machine.coord.key_string()),
    )
    .with_effect(ToolEffect::UpdateMachine {
        coord: machine.coord.clone(),
        updated: Box::new(updated),
    })
}

fn handle_item_frame_paste_stick(
    current_data: &ToolData,
    ctx: &ToolInteractionContext,
) -> ToolResult {
    if ctx.sneaking {
        if let Some(stack) = &ctx.secondary_item {
            return ToolResult::ok(
                ToolMessage::new("networks.tool.frame_paste_copied")
                    .with_arg("item", stack.key.searchable_name()),
            )
            .with_data(ToolData::ItemFrameTemplate {
                template: stack.key.clone(),
            });
        }
        return ToolResult::err(ToolMessage::new("networks.error.no_template_set"));
    }

    let ToolData::ItemFrameTemplate { template } = current_data else {
        return ToolResult::err(ToolMessage::new("networks.error.no_template_set"));
    };

    if let Some(machine) = &ctx.target_machine {
        let mut updated = machine.clone();
        if updated.template_items.is_empty() {
            updated.template_items.push(Some(template.clone()));
        } else {
            updated.template_items[0] = Some(template.clone());
        }
        return ToolResult::ok(
            ToolMessage::new("networks.tool.frame_paste_applied")
                .with_arg("item", template.searchable_name()),
        )
        .with_effect(ToolEffect::UpdateMachine {
            coord: machine.coord.clone(),
            updated: Box::new(updated),
        });
    }

    if let Some(coord) = &ctx.target_coord {
        return ToolResult::ok(
            ToolMessage::new("networks.tool.frame_paste_applied")
                .with_arg("item", template.searchable_name()),
        )
        .with_effect(ToolEffect::PasteItemFrameTemplate {
            target_coord: coord.clone(),
            template: template.clone(),
        });
    }

    ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"))
}

fn handle_item_mover(current_data: &ToolData, ctx: &ToolInteractionContext) -> ToolResult {
    let Some(target_coord) = ctx
        .target_machine
        .as_ref()
        .map(|m| m.coord.clone())
        .or_else(|| ctx.target_coord.clone())
    else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_storage"));
    };

    let buffered = match current_data {
        ToolData::ItemMoverBuffer { stored } => stored.clone(),
        _ => None,
    };

    // Shift+Right-Click extracts from target into ItemMover buffer (only when buffer is empty).
    if ctx.sneaking {
        if buffered.as_ref().is_some_and(|s| !s.is_empty()) {
            return ToolResult::err(ToolMessage::new("networks.tool.item_mover_full"));
        }
        let Some(stack) = ctx.secondary_item.clone().filter(|s| !s.is_empty()) else {
            return ToolResult::err(ToolMessage::new("networks.tool.item_mover_empty"));
        };
        return ToolResult::ok(
            ToolMessage::new("networks.tool.item_mover_loaded")
                .with_arg("amount", stack.amount.to_string())
                .with_arg("item", stack.key.searchable_name()),
        )
        .with_data(ToolData::ItemMoverBuffer {
            stored: Some(stack.clone()),
        })
        .with_effect(ToolEffect::ExtractFromStorage {
            coord: target_coord,
            stack,
        });
    }

    // Right-Click deposits buffered items into target.
    let Some(stack) = buffered.filter(|s| !s.is_empty()) else {
        return ToolResult::err(ToolMessage::new("networks.tool.item_mover_empty"));
    };
    ToolResult::ok(
        ToolMessage::new("networks.tool.item_mover_deposited")
            .with_arg("amount", stack.amount.to_string())
            .with_arg("item", stack.key.searchable_name()),
    )
    .with_data(ToolData::ItemMoverBuffer { stored: None })
    .with_effect(ToolEffect::DepositToStorage {
        coord: target_coord,
        stack,
    })
}

fn handle_info_tool(ctx: &ToolInteractionContext) -> ToolResult {
    let Some(machine) = &ctx.target_machine else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    };
    ToolResult::ok(
        ToolMessage::new("networks.tool.info_tool_report")
            .with_arg("item_id", machine.item_id.clone())
            .with_arg("coord", machine.coord.key_string())
            .with_arg("access", format!("{:?}", machine.access_mode))
            .with_arg("filter", format!("{:?}", machine.filter_mode))
            .with_arg("match_opt", format!("{:?}", machine.match_option))
            .with_arg("distance", machine.max_distance.to_string()),
    )
}

fn handle_status_viewer(ctx: &ToolInteractionContext) -> ToolResult {
    let Some(machine) = &ctx.target_machine else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    };
    let status = ctx
        .machine_status
        .clone()
        .unwrap_or_else(|| "working".to_string());
    ToolResult::ok(
        ToolMessage::new("networks.tool.status_viewer_report")
            .with_arg("coord", machine.coord.key_string())
            .with_arg("status", status),
    )
}

fn handle_chain_brush(current_data: &ToolData, ctx: &ToolInteractionContext) -> ToolResult {
    if ctx.sneaking && ctx.target_coord.is_none() {
        return ToolResult::ok(ToolMessage::new("networks.tool.chain_brush_cleared"))
            .with_data(ToolData::ChainSelection {
                targets: Vec::new(),
            });
    }
    let Some(coord) = ctx.target_coord.clone() else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    };
    let mut targets = match current_data {
        ToolData::ChainSelection { targets } => targets.clone(),
        _ => Vec::new(),
    };
    if !targets.contains(&coord) {
        targets.push(coord.clone());
    }
    let count = targets.len();
    ToolResult::ok(
        ToolMessage::new("networks.tool.chain_brush_added")
            .with_arg("coord", coord.key_string())
            .with_arg("count", count.to_string()),
    )
    .with_data(ToolData::ChainSelection { targets })
}

fn handle_chain_configurator(current_data: &ToolData, ctx: &ToolInteractionContext) -> ToolResult {
    let Some(machine) = &ctx.target_machine else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    };
    if !matches!(
        machine.node_type,
        NodeType::ChainGrabber | NodeType::ChainPusher | NodeType::ChainTransceiver
    ) {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    }

    if ctx.sneaking {
        return ToolResult::ok(ToolMessage::new("networks.tool.chain_brush_cleared"))
            .with_effect(ToolEffect::BindChainTargets {
                machine_coord: machine.coord.clone(),
                targets: Vec::new(),
            });
    }

    let ToolData::ChainSelection { targets } = current_data else {
        return ToolResult::err(ToolMessage::new("networks.error.tool_not_bound"));
    };
    ToolResult::ok(
        ToolMessage::new("networks.tool.chain_config_bound")
            .with_arg("count", targets.len().to_string())
            .with_arg("coord", machine.coord.key_string()),
    )
    .with_effect(ToolEffect::BindChainTargets {
        machine_coord: machine.coord.clone(),
        targets: targets.clone(),
    })
}

fn handle_channel_configurator(current_data: &ToolData, ctx: &ToolInteractionContext) -> ToolResult {
    let Some(machine) = &ctx.target_machine else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    };
    if machine.node_type != NodeType::EnderDrive {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_network_block"));
    }

    if ctx.sneaking {
        let ch = machine
            .extra
            .get("channel_id")
            .and_then(|v| v.as_str())
            .unwrap_or("default")
            .to_string();
        return ToolResult::ok(
            ToolMessage::new("networks.tool.channel_config_copied").with_arg("channel", ch.clone()),
        )
        .with_data(ToolData::ChannelClipboard { channel_id: ch });
    }

    let ToolData::ChannelClipboard { channel_id } = current_data else {
        return ToolResult::err(ToolMessage::new("networks.error.tool_not_bound"));
    };
    if channel_id.trim().is_empty() {
        return ToolResult::err(ToolMessage::new("networks.error.empty_channel"));
    }

    ToolResult::ok(
        ToolMessage::new("networks.tool.channel_config_set")
            .with_arg("coord", machine.coord.key_string())
            .with_arg("channel", channel_id.clone()),
    )
    .with_effect(ToolEffect::SetEnderDriveChannel {
        coord: machine.coord.clone(),
        channel_id: channel_id.clone(),
    })
}

fn handle_container_filler(current_data: &ToolData, ctx: &ToolInteractionContext) -> ToolResult {
    if ctx.sneaking {
        let Some(stack) = &ctx.secondary_item else {
            return ToolResult::err(ToolMessage::new("networks.error.no_template_set"));
        };
        let fill_amount = stack.amount.clamp(1, 2304) as i32;
        return ToolResult::ok(
            ToolMessage::new("networks.tool.container_filler_set")
                .with_arg("item", stack.key.searchable_name())
                .with_arg("amount", fill_amount.to_string()),
        )
        .with_data(ToolData::ContainerFiller {
            template: stack.key.clone(),
            fill_amount,
        });
    }

    let ToolData::ContainerFiller {
        template,
        fill_amount,
    } = current_data
    else {
        return ToolResult::err(ToolMessage::new("networks.error.no_template_set"));
    };
    let Some(stats) = &ctx.network_stats else {
        return ToolResult::err(ToolMessage::new("networks.error.no_network_connected"));
    };
    let Some(container_coord) = ctx.target_coord.clone() else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_storage"));
    };

    ToolResult::ok(
        ToolMessage::new("networks.tool.container_filler_filled")
            .with_arg("coord", container_coord.key_string())
            .with_arg("amount", fill_amount.to_string())
            .with_arg("item", template.searchable_name()),
    )
    .with_effect(ToolEffect::FillContainerFromNetwork {
        controller: stats.controller.clone(),
        container_coord,
        template: template.clone(),
        amount: *fill_amount,
    })
}

fn handle_collect_rune(current_data: &ToolData, ctx: &ToolInteractionContext) -> ToolResult {
    // Shift+Right-Click on a NetworkController binds the CollectRune.
    if ctx.sneaking
        && let Some(machine) = &ctx.target_machine
        && machine.node_type == NodeType::Controller
    {
        return ToolResult::ok(
            ToolMessage::new("networks.tool.collect_rune_bound")
                .with_arg("coord", machine.coord.key_string()),
        )
        .with_data(ToolData::CollectRune {
            controller: machine.coord.clone(),
            enabled: true,
        })
        .with_effect(ToolEffect::BindCollectRune {
            player_uuid: ctx.player_uuid,
            controller: machine.coord.clone(),
            enabled: true,
        });
    }

    // Otherwise toggle auto-collect enabled state if already bound.
    let ToolData::CollectRune {
        controller,
        enabled,
    } = current_data
    else {
        return ToolResult::err(ToolMessage::new("networks.error.not_a_controller"));
    };
    let next = !*enabled;
    ToolResult::ok(
        ToolMessage::new("networks.tool.collect_rune_toggled")
            .with_arg("state", if next { "ON" } else { "OFF" }),
    )
    .with_data(ToolData::CollectRune {
        controller: controller.clone(),
        enabled: next,
    })
    .with_effect(ToolEffect::BindCollectRune {
        player_uuid: ctx.player_uuid,
        controller: controller.clone(),
        enabled: next,
    })
}

/// Pure helper checking whether a player's tool carrying `ToolData::CollectRune` should
/// auto-collect mob/block drops into its bound controller.
pub fn collect_rune_target(data: &ToolData) -> Option<&BlockCoord> {
    match data {
        ToolData::CollectRune {
            controller,
            enabled: true,
        } => Some(controller),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn overworld(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new("minecraft:overworld", x, y, z)
    }

    #[test]
    fn tool_id_roundtrip_covers_all_tools() {
        let all = [
            ToolKind::NetworkProbe,
            ToolKind::NetworkCrayon,
            ToolKind::NetworkConfigurator,
            ToolKind::NetworkWirelessConfigurator,
            ToolKind::NetworkRemote { tier: 1 },
            ToolKind::NetworkRemote { tier: 2 },
            ToolKind::NetworkRemote { tier: 3 },
            ToolKind::NetworkRemote { tier: 4 },
            ToolKind::NetworkRake,
            ToolKind::NetworkAdminDebugger,
            ToolKind::CargoNodeQuickTool,
            ToolKind::DueMachineConfigurator,
            ToolKind::ItemFramePasteStick,
            ToolKind::ItemMover,
            ToolKind::NetworksInfoTool,
            ToolKind::StatusViewer,
            ToolKind::ChainBrush,
            ToolKind::ChainConfigurator,
            ToolKind::ChannelConfigurator,
            ToolKind::ContainerFiller,
            ToolKind::CollectRune,
        ];
        for tool in all {
            let id = tool.item_id();
            assert_eq!(ToolKind::from_item_id(id), Some(tool), "failed for {id}");
        }
    }

    #[test]
    fn configurator_copy_and_paste_directional_settings() {
        let mut src = NetworkMachineData::new(overworld(0, 64, 0), "NTW_PUSHER", NodeType::Pusher);
        src.facing = Facing::East;
        src.filter_mode = FilterMode::Blacklist;
        src.match_option = MatchOption::MaterialOnly;
        src.template_items = vec![Some(ItemKey::vanilla("minecraft:diamond"))];

        let mut copy_ctx = ToolInteractionContext::new(1, overworld(0, 64, 1));
        copy_ctx.sneaking = true;
        copy_ctx.target_machine = Some(src);
        let copied = handle_tool_use(ToolKind::NetworkConfigurator, &ToolData::None, &copy_ctx);
        assert!(copied.success);
        let clip_data = copied.updated_tool_data.unwrap();

        let dst = NetworkMachineData::new(overworld(5, 64, 0), "NTW_PUSHER", NodeType::Pusher);
        let mut paste_ctx = ToolInteractionContext::new(1, overworld(5, 64, 1));
        paste_ctx.target_machine = Some(dst);
        let pasted = handle_tool_use(ToolKind::NetworkConfigurator, &clip_data, &paste_ctx);
        assert!(pasted.success);
        match &pasted.effects[0] {
            ToolEffect::UpdateMachine { updated, .. } => {
                assert_eq!(updated.facing, Facing::East);
                assert_eq!(updated.filter_mode, FilterMode::Blacklist);
                assert_eq!(updated.match_option, MatchOption::MaterialOnly);
                assert_eq!(updated.template_items.len(), 1);
            }
            other => panic!("unexpected effect: {other:?}"),
        }
    }

    #[test]
    fn remote_tiers_enforce_range_and_dimension_rules() {
        let binding = ToolData::RemoteBinding {
            grid_coord: overworld(0, 64, 0),
            controller_coord: Some(overworld(0, 64, 1)),
        };

        // Tier 1 (max 150) fails at 200 blocks
        let far_ctx = ToolInteractionContext::new(1, overworld(200, 64, 0));
        let r1 = handle_tool_use(ToolKind::NetworkRemote { tier: 1 }, &binding, &far_ctx);
        assert!(!r1.success);
        assert_eq!(r1.messages[0].i18n_key, "networks.tool.remote_out_of_range");

        // Tier 2 (max 500) succeeds at 200 blocks
        let r2 = handle_tool_use(ToolKind::NetworkRemote { tier: 2 }, &binding, &far_ctx);
        assert!(r2.success);
        assert!(matches!(r2.effects[0], ToolEffect::OpenRemoteGrid { .. }));

        // Tier 3 (same-dim unlimited) succeeds at 50_000 blocks, fails in Nether
        let very_far = ToolInteractionContext::new(1, overworld(50_000, 64, 0));
        assert!(handle_tool_use(ToolKind::NetworkRemote { tier: 3 }, &binding, &very_far).success);

        let nether_ctx =
            ToolInteractionContext::new(1, BlockCoord::new("minecraft:the_nether", 0, 64, 0));
        let r3_nether = handle_tool_use(ToolKind::NetworkRemote { tier: 3 }, &binding, &nether_ctx);
        assert!(!r3_nether.success);
        assert_eq!(
            r3_nether.messages[0].i18n_key,
            "networks.tool.remote_wrong_dimension"
        );

        // Tier 4 (cross-dim unlimited) succeeds in Nether
        let r4_nether = handle_tool_use(ToolKind::NetworkRemote { tier: 4 }, &binding, &nether_ctx);
        assert!(r4_nether.success);
    }

    #[test]
    fn wireless_chain_and_collect_rune_workflows() {
        // Wireless binding
        let tx = NetworkMachineData::new(
            overworld(1, 64, 1),
            "NTW_WIRELESS_TRANSMITTER",
            NodeType::WirelessTransmitter,
        );
        let rx = NetworkMachineData::new(
            overworld(50, 64, 50),
            "NTW_WIRELESS_RECEIVER",
            NodeType::WirelessReceiver,
        );
        let mut ctx1 = ToolInteractionContext::new(1, overworld(1, 64, 2));
        ctx1.target_machine = Some(tx);
        let res1 = handle_tool_use(ToolKind::NetworkWirelessConfigurator, &ToolData::None, &ctx1);
        assert!(res1.success);

        let mut ctx2 = ToolInteractionContext::new(1, overworld(50, 64, 51));
        ctx2.target_machine = Some(rx);
        let res2 = handle_tool_use(
            ToolKind::NetworkWirelessConfigurator,
            &res1.updated_tool_data.unwrap(),
            &ctx2,
        );
        assert!(res2.success);
        assert!(matches!(res2.effects[0], ToolEffect::BindWireless { .. }));

        // CollectRune binding & toggle
        let ctrl =
            NetworkMachineData::new(overworld(10, 70, 10), "NTW_CONTROLLER", NodeType::Controller);
        let mut bind_ctx = ToolInteractionContext::new(42, overworld(10, 70, 11));
        bind_ctx.sneaking = true;
        bind_ctx.target_machine = Some(ctrl);
        let bound = handle_tool_use(ToolKind::CollectRune, &ToolData::None, &bind_ctx);
        assert!(bound.success);
        let rune_data = bound.updated_tool_data.unwrap();
        assert_eq!(collect_rune_target(&rune_data), Some(&overworld(10, 70, 10)));

        // Toggle off
        let toggle_ctx = ToolInteractionContext::new(42, overworld(10, 70, 11));
        let toggled = handle_tool_use(ToolKind::CollectRune, &rune_data, &toggle_ctx);
        assert!(toggled.success);
        assert_eq!(
            collect_rune_target(&toggled.updated_tool_data.unwrap()),
            None
        );
    }

    #[test]
    fn admin_debugger_requires_op_and_rake_preserves_data() {
        let machine =
            NetworkMachineData::new(overworld(3, 64, 3), "NTW_QUANTUM_STORAGE_1", NodeType::QuantumStorage);
        let mut ctx = ToolInteractionContext::new(7, overworld(3, 64, 4));
        ctx.target_machine = Some(machine);
        ctx.is_op = false;

        let denied = handle_tool_use(ToolKind::NetworkAdminDebugger, &ToolData::None, &ctx);
        assert!(!denied.success);
        assert_eq!(denied.messages[0].i18n_key, "networks.error.no_permission");

        ctx.is_op = true;
        let ok = handle_tool_use(ToolKind::NetworkAdminDebugger, &ToolData::None, &ctx);
        assert!(ok.success);

        let raked = handle_tool_use(ToolKind::NetworkRake, &ToolData::None, &ctx);
        assert!(raked.success);
        assert!(matches!(
            raked.effects[0],
            ToolEffect::HarvestNetworkBlock { ref item_id, .. } if item_id == "NTW_QUANTUM_STORAGE_1"
        ));
    }
}
