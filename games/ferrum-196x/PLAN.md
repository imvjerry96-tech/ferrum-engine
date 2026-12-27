# FERRUM 196X — Kế hoạch dài hạn

Asymmetric action arena / MOBA trên Ferrum engine. Thiết kế: `GDD.md`.
Kanban cập nhật qua từng phiên; mỗi slice = 1 commit + push.

## Kanban

### [Done]
- [x] Setup: clone engine, scaffold game, build + `--check` pass (2026-12-15)
- [x] Ý tưởng user → GDD v0.1; rename `moba` → `ferrum-196x` (2026-12-15)
- [x] Chốt design: 6v3, tiến hóa 3 tầng + phạt XP khi chết, xe lái được (Fortnite-style), người dân kêu cứu báo động Hunters (2026-12-15)

### [Doing]
- [ ] Phase 0: engine survey — SURFACE.md + gap list cho 196X

### [To Do]

**Phase 0 — Engine survey (trước khi code game)**
- [ ] `--describe classes --describe-md` → SURFACE.md: input, physics, network, UI, animation surface
- [ ] Gap list cho 196X: TPS camera rig, selection/targeting, team/faction, pathfinding đô thị, in-game HUD

**Phase 1 — Vertical slice: 1 district chơi được**
- [ ] TPS controller: di chuyển, camera orbit/aim, va chạm tòa nhà
- [ ] 1 Hunter class + 1 Anomaly class mẫu: basic attack, health, death
- [ ] District nhỏ: street + 2-3 building, 1 nest mẫu

**Phase 2 — Asymmetric core loop**
- [ ] Biomass + tiến hóa Anomaly (đổi hình via morph/model swap, đổi skill set)
- [ ] Gold/XP từ farm quái con; shop trang bị ở khu quân sự
- [ ] Người dân + quái con spawn (resource cho cả 2 phe)
- [ ] Người dân kêu cứu → alert Hunters gần đó (mạng cảnh báo sớm)

**Phase 3 — Match flow & objectives**
- [ ] Win/lose: phá Nests vs hấp thụ Nhà máy hạt nhân
- [ ] Phase tiến hóa cuối game (late-game càn quét)
- [ ] Respawn về trụ chính + phạt XP khi Anomaly chết, end screen

**Phase 4 — Class system đầy đủ**
- [ ] 4 role/phe: Đỡ đòn / Sát thương / Hỗ trợ / Trinh sát–Sát thủ (chốt danh sách với user)
- [ ] Skill sets: cooldown, targeting (point/target/area), projectile, AoE, status effects

**Phase 5 — Vehicles & equipment**
- [ ] Phương tiện cơ giới (mở rộng `Car` prop): người chơi lên/lái/xuống xe (Fortnite-style), gọi tiếp tế
- [ ] Vũ khí công nghệ cao, giáp trụ nâng cấp

**Phase 6 — Multiplayer (ferrum_net: host/join, relay, lag compensation)**
- [ ] Server-authoritative unit state, client prediction
- [ ] Test in-process real-socket trước, 2-process `#[ignore]` sau

**Phase 7 — Open-city map**
- [ ] Thành phố mở đa tầng: street ↔ rooftop, khu dân cư / quân sự / nhà máy
- [ ] Neon retro-futurism props, khu phố đổ nát

**Phase 8 — HUD/UI + content**
- [ ] Minimap, health bars, ability icons, shop, scoreboard
- [ ] Models/animation (RON + glb + auto_rig), sounds, VFX, balance

**Phase 9 — Release**
- [ ] Packaging, README, playtest

## Ghi chú kỹ thuật
- Game crate: `games/ferrum-196x` (workspace member, deps `.workspace = true`).
- Build: `cargo build -p ferrum-196x`; check: `cargo run -p ferrum-196x -- --check`.
- Level: `content/levels/main.ron`. Editor: `cargo run -p ferrum-196x -- --edit`.
- Component mới wire 3 chỗ: `components/mod.rs` + `registry.rs` + use site.
- GPU: basalt-muse giữ ~15GB GPU1 — window test cần chỗ trống hoặc chạy headless.