# Stage 4：真实 Fabric 26.3 客户端 Masa / Syncmatica 联调核对清单

由于 `horizon-ctl --headless` / `--offscreen` 不会发送 Masa 系模组自定义信道载荷（`servux:*`、`syncmatica:main`），本清单用于真实客户端（Fabric 26.3 + MiniHUD + Litematica + Syncmatica）最终收口核验。

## 1. Servux 协议核验
- [ ] **信道注册**：客户端进服后，服务端日志无 `play_raw` 解码错误，`servux:*` 通道握手正常。
- [ ] **结构边界框（`servux:structures`）**：在 MiniHUD 开启结构边界渲染，进入下界要塞与主世界女巫小屋，核对边界框与实际结构位置（重点评估 12 点采样的精度是否满足生电需求）。
- [ ] **HUD 元数据与权限门控（`servux:hud_metadata`）**：
  - 普通玩家：可正常查看 TPS、MSPT、刷怪上限（8 分类）与天气，但**不应**泄露世界种子（除非授予权限）。
  - OP 玩家：可正常获取世界种子与完整元数据。
- [ ] **实体与容器隐私（`servux:entity_data`）**：普通玩家查看他人实体时，确认玩家背包/末影箱隐私门控生效。
- [ ] **Litematica 大包传输（`servux:litematics`）**：加载含大量箱子/漏斗的原理图执行批量读取与创造粘贴，确认 `PacketSplitter` 分片重组无断包、无踢出。

## 2. Syncmatica 双端同步核验
- [ ] **握手与特性协商**：两个客户端先后进服，确认 `VersionHandshakeServer` 与 `FeatureSet` 正常完成。
- [ ] **上传与广播**：客户端 A 上传一份 `.litematic`（> 64 KiB 以触发多次 16 KiB 停等分片），确认 `<instance_dir>/syncmatics/<hash>.litematic` 与 `<world_dir>/syncmatica/placements.json` 落盘，且客户端 B 实时收到放置广播并可完整下载。
- [ ] **修改锁与配额**：客户端 A 锁定修改期间，客户端 B 尝试修改应被拒绝；超出单人配额上传时应返回中文拦截提示。
- [ ] **管理指令**：OP 执行 `/akai syncmatica list` 与 `/akai syncmatica delete <id>`，确认双端同步移除。

## 3. 异常录制
- 如遇偶发协议或同步异常，可在对应客户端或脚本中执行：
  ```bash
  horizon-ctl record-start akai-bug
  # 复现问题后：
  horizon-ctl record-stop --export
  ```
