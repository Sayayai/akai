# Akai 本地全链路联调指南（虚空测试岛 + Fabric 26.3 + Masa + minecraft-mod-mcp）

本地开发联调已全面切换为 **Horizon 26.3 原生服务端 + 虚空测试岛地图 + Fabric 26.3 真实客户端（Fabric API + MaLiLib + MiniHUD + Litematica + Syncmatica + `minecraft-mod-mcp`）**，替代旧版 Rust 无头客户端。

## 1. 虚空测试岛地图布局（`scripts/e2e/build_test_map.py`）

服务端使用 `minecraft:flat` + `{"biome":"minecraft:the_void","layers":[{"block":"minecraft:air","height":1}]}` 生成纯虚空世界，并自动 `forceload` 构建 33×41 测试岛（中心 `(0, 64, 0)`）：

| 区域 | 坐标范围 | 预置内容 | 验证模块 |
|------|----------|----------|----------|
| **Zone 1 出生与指令中心** | `(0, 64, 0)` | 白色混凝土平台、金块出生点 | `info/` Tab 信息栏（TPS/MSPT/Mobcaps）、中文配置、`/akai status`、`/sethome h` + `/home` Tab 补全、`/warp`、`/back` |
| **Zone 2 快捷盒子测试站** | `(8, 64, 0)` ~ `(8, 64, 4)` | 箱子（青色/红色潜影盒、末影箱、工作台、禁用熔炉）、木桶（黄绿色潜影盒、切石机、铁砧）、末影箱 | 手持右键、背包内右键（`window == 0`）、箱子/木桶内右键（`window != 0`）、打包与防嵌套 |
| **Zone 3 快捷村民围栏与载具区** | `(-9.5, 64, 0.5)` ~ `(-6, 64, 4)` | 图书管理员（经验修补 I 附魔书 + 书架 + 纸）、针叶林农民、铁轨矿车、橡木船 | 潜行空手右键拾取、客户端多语言中文交易 Lore、地面与载具（船/矿车）放置 |
| **Zone 4 Servux & Syncmatica 投影区** | `(-4, 64, 12)` ~ `(6, 68, 18)` | 黄色投影落位框、5×5×5 参考亭子 + 含 NBT 物品箱子、自动生成真 MC 26.3（DataVersion 5023）Litematica v7 投影 `akai_test_pavilion.litematic` | `servux:hud_metadata`、`servux:entity_data`、`servux:structures`、`servux:litematics`、`syncmatica:main` 握手与共享投影 |

## 2. 一键运行命令

```bash
# 1) 查看所有已注册的测试区域（代码定义，不向仓库提交二进制存档）
python3 scripts/e2e/build_test_map.py --list-zones

# 2) 快速自检（无需 Mojang 游戏资产，PR CI 同款检查）
python3 scripts/e2e/build_test_map.py --self-test
python3 scripts/e2e/akai_fabric_mcp_e2e.py --self-test

# 3) 仅导出测试地图清单与真 `.litematic` 投影文件（支持 --zones 筛选区域）
python3 scripts/e2e/build_test_map.py --out-dir /tmp/akai-test-map

# 4) 完整实机联调（每次默认新建干净虚空存档；可加 --work-dir 保留现场用于排查，加 --only / --zones 按模块聚焦）
./scripts/e2e/run_akai_e2e.sh \
  --bin-dir /path/to/horizon-linux-x86_64 \
  --server-sdk /path/to/horizon-server-sdk \
  --resources-dir /path/to/26.3-resources \
  --java /path/to/jdk25/bin/java \
  --headless-xvfb
```

## 3. 如何扩展新模块的测试区域（Test-Map-as-Code）

测试地图完全采用**代码声明式注册**（`scripts/e2e/build_test_map.py`），不向 Git 提交任何二进制 `.mca` / `level.dat` 存档，每次运行均由代码在全新虚空世界中确定性重建。新增模块测试区只需添加一个 `@register_zone(...)` 函数：

```python
@register_zone(
    zone_id="my_new_module",
    label="Zone 5 — My New Module",
    origin=[0, 64, -12],
    tests=["my_case_1"],
    kit_commands=lambda player: [f"give {player} minecraft:compass 1"],
)
def _zone_my_new_module() -> list[str]:
    return [
        "fill -2 63 -14 2 63 -10 minecraft:purple_concrete",
        "setblock 0 64 -12 minecraft:beacon",
    ]
```

注册后会自动纳入 `map_manifest.json`、`--list-zones`、`--zones` 筛选、玩家初始套件以及实机测试建图流程。

## 4. 人工/可视化补充核对清单
- [ ] **Tab 信息栏（`info/`）**：按住 `Tab` 键核对底部 `TPS / MSPT` 颜色阈值与 8 分类刷怪上限行显示。
- [ ] **快捷盒子（背包 & 容器）**：在玩家背包（`E`）与 Zone 2 箱子内右键青色潜影盒，确认无吞物品/无刷物品并正确打开内容。
- [ ] **快捷村民中文交易**：在 Zone 3 潜行右键图书管理员后，悬停头颅确认中文客户端显示 `村民（图书管理员）`、`职业：图书管理员`、`等级：学徒`、`12x 绿宝石 + 书 -> 经验修补 I`；切换英文客户端确认自动显示英文。
- [ ] **MiniHUD & Litematica（Servux）**：按 `H` 核对 MiniHUD 显示服务端 TPS/MSPT/Mobcaps 与结构边界框；查看 Zone 4 参考箱子 NBT 预览。
- [ ] **Syncmatica 共享投影**：按 `M` 加载 `schematics/akai_test_pavilion.litematic` 并共享上传，确认 `<server>/syncmatics/<hash>.litematic` 与 `world/syncmatica/placements.json` 落盘，执行 `/akai syncmatica list` 与 `/akai syncmatica delete <id>`（支持 Tab 补全）确认同步移除。
