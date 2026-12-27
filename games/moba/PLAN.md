# MOBA project — Ferrum engine

Dự án dài hạn: làm game MOBA trên ferrum engine (Rust, Unreal-like).
Kanban cập nhật qua từng phiên; mỗi slice = 1 commit, push ngay.

## Kanban

### [Done]
- [x] Setup: clone engine, `scaffold moba` → `games/moba`, build + `--check` pass (2026-12-15)

### [Doing]
- (chờ ý tưởng từ user để chốt hero/map/abilities)

### [To Do]

**Phase 0 — Engine survey (trước khi code game)**
- [ ] `--describe classes --describe-md` → SURFACE.md: list input, physics, network, UI, animation surface
- [ ] Xác định cần thêm gì vào engine: selection box, camera RTS/MOBA, navmesh/pathfinding, faction/team

**Phase 1 — Skeleton chơi được**
- [ ] Camera MOBA (top-down, pan/zoom, follow hero)
- [ ] Hero: click-to-move, select, basic attack
- [ ] Ground + obstacle collision

**Phase 2 — Unit & combat**
- [ ] Teams/factions (ally/enemy), health, damage, death
- [ ] Minions spawn theo wave, đi theo lane
- [ ] Tower: attack range, target priority, damage

**Phase 3 — Abilities**
- [ ] Skill system: cooldown, mana/energy, cast targeting (point/target/area)
- [ ] Projectile + AoE + status effects (stun, slow, buff…)
- [ ] 3-4 hero skills mẫu (chờ ý tưởng user)

**Phase 4 — Match flow**
- [ ] Map: 2-3 lane, jungle, river
- [ ] Gold/XP, level up, respawn
- [ ] Win/lose condition (phá core/nexus), end screen

**Phase 5 — Multiplayer (ferrum_net đã có: host/join, relay, lag compensation)**
- [ ] Server-authoritative unit state, client prediction
- [ ] 1v1 hoặc 5v5 thử nghiệm

**Phase 6 — UI/HUD**
- [ ] Minimap, health bars, ability icons + cooldown, shop, scoreboard

**Phase 7 — Content & polish**
- [ ] Models/animation (RON model + glb import + auto_rig), sounds, VFX
- [ ] Balance, AI minion/tower đơn giản

**Phase 8 — Release**
- [ ] Packaging, README, playtest

## Ghi chú kỹ thuật
- Game crate: `games/moba` (workspace member, deps `.workspace = true`).
- Build: `cargo build -p moba`; check: `cargo run -p moba -- --check`.
- Level: `games/moba/content/levels/main.ron`. Editor: `cargo run -p moba -- --edit`.
- Network test pattern: in-process real-socket trước, 2-process `#[ignore]` sau (skill ferrum-engine).
- Component mới wire 3 chỗ: `components/mod.rs` + `registry.rs` + use site.