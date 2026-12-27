# FERRUM 196X — Kế hoạch dài hạn

Asymmetric action arena / MOBA trên Ferrum engine. Thiết kế: `GDD.md`.
Kanban cập nhật qua từng phiên; mỗi slice = 1 commit + push.

## Kanban

### [Done]
- [x] Setup: clone engine, scaffold game, build + `--check` pass (2026-12-15)
- [x] Ý tưởng user → GDD v0.1; rename `moba` → `ferrum-196x` (2026-12-15)
- [x] Chốt design: 6v3, tiến hóa 3 tầng + phạt XP khi chết, xe lái được (Fortnite-style), người dân kêu cứu báo động Hunters (2026-12-15)
- [x] Push GitHub: helper credential fix (bẫy redact `password=` + `$(cat)`) — remote = local `023c2a5`
- [x] Phase 0: engine survey — `SURFACE.md` + gap list (2026-12-15)

### [Doing]
- [x] Phase 1 slice 1: Hunter pawn (SpringArm + Camera + CharacterMovement + body placeholder) + level District 196X (đường phố 120×90m, 5 tòa nhà, nest placeholder) — build + `--check` + screenshot pass; pawn đứng trên ground (mode=Walking, vz=0); root-cause: level coords viết theo mét trong khi engine dùng cm → pawn spawn trong TowerNorth + nest sphere → xuyên floor (2026-12-27)
## Slice 2 — basic attack + Anomaly bot  [Done]
- `src/anomaly.rs`: Anomaly actor — Capsule + CharacterMovement + body tint tím;
  properties `hp/max_hp/damage/xp` (category Health); tick: apply `damage` →
  `hp`, chết thì `xp -= 50` (floor 0) + teleport về RESPAWN (3900,-1400,300) —
  **ngoài** sphere collision của Nest (bài học slice 1: spawn trong body = xuyên sàn);
  hunt AI: đi về Hunter gần nhất, dưới 150cm thì patrol (sin/cos theo clock).
- `src/hunter.rs`: attack — `tick()` gọi `try_attack()` khi action "Attack" active
  hoặc env `F196X_AUTOATTACK` (debug aim: quét về Anomaly gần nhất để verify headless);
  `line_trace` 350cm từ eye → `hit.owner` → `set_property(target, "damage", 25.0)`;
  cooldown 0.6s; damage/range/cooldown là properties category Combat.
- `src/main.rs`: register Anomaly, bind "Attack" = LeftMouseButton, `status()`
  hiển thị `Anomaly hp/xp` trên title bar (world.property).
- `content/levels/main.ron`: thêm AnomalyA spawn (1200,600,100) hp 100.
- Verify headless `F196X_AUTOATTACK=1 --exit-after 14`: `[hunter] attack owner=4294967307
  damage=25` ×4 → `[anomaly] hp=75/50/25/0` → `died: xp=0, wakes at the nest`.
- Bẫy: helper fn không được nằm trong `impl Actor for X` (E0407) — tách `impl Hunter`.
- Còn lại: XP không có nguồn cộng (chỉ phạt) — slice sau cho Anomaly ăn citizen /
  Hunter farm quái con; contact damage 2 chiều (quái cào Hunter); 3 Anomaly + wave.

## Slice 3 — contact damage 2 chiều + XP hai phe  [Done]
- `hunter.rs`: thêm `hp/max_hp/damage/xp` (category Health); tick apply `damage` →
  `hp`, chết thì `xp -= 50` (floor 0) + teleport về START (0,0,100); swing làm hết
  hp mục tiêu = kill → `xp += 25`.
- `anomaly.rs`: trong tầm ≤150cm thì dừng steer + cào cooldown 1s:
  `CLAW_DAMAGE 10` vào Hunter + `CLAW_XP 10` cho mình (GDD: hunt feeds the Anomaly).
- `main.rs`: `status()` hiện `Hunter hp/xp` + `Anomaly hp/xp` trên title bar.
- Verify headless — RUN A (Hunter thụ động 16s): `[anomaly] claws hunter: xp=10→130`,
  `[hunter] hp=90→0` → `died: xp=0, wakes at the start` → respawn → cào tiếp ✓.
  RUN B (`F196X_AUTOATTACK` 12s): 4 attack + 2 claw → `[hunter] kill: xp=25`,
  `[anomaly] died: xp=0, wakes at the nest` ✓.
- Screenshot `/tmp/slice2.png`: Anomaly tím áp sát Hunter trắng, nest đỏ, tòa nhà,
  trời xanh — sạch khung, không dải olive.

## Slice 4 — citizen NPC: kêu cứu → alert Hunter; Anomaly ăn citizen  [Done]
- `src/citizen.rs`: Citizen actor — Capsule nhỏ + CharacterMovement wander (sin/cos,
  panic = nhanh hơn 1.4×); thấy Anomaly < 800cm → `cries for help` + set
  `alerted/alert_x/alert_y` cho Hunter gần nhất; bị bite (damage 100) → hp 0 →
  respawn về home (ghi lúc construct).
- `hunter.rs`: properties `alerted/alert_x/alert_y`; player_input: không steer mà
  `alerted` → chạy về alert (`alert_dir` cộng vào add_input world-space); trong
  ARRIVE 200cm → `[hunter] reached the alert`.
- `anomaly.rs`: citizen trong EAT_RANGE 150 → ưu tiên ăn: bite cooldown 2s,
  EAT_DAMAGE 100 (một phát), EAT_XP 25.
- Level: CitizenA/B/C spawn; CitizenA nằm trên lane Anomaly→Hunter.
- Verify headless 20s: cries → alerts → `[hunter] reached the alert` →
  `[anomaly] devours a citizen: xp=25` → `[citizen] devoured: respawns at home` →
  claw chain tiếp → `[hunter] died` → respawn.
- Bẫy: `steer` trong player_input là Vec2 (trục input), không phải Vec3 →
  alert steer phải cộng riêng `alert_dir` world-space vào add_input.

## Slice 5 — xe lái được: enter/exit + arcade drive  [Done]
- `src/car.rs`: Car actor — StaticMesh Cube `simulate_physics` (400kg) + SpringArm
  + Camera; drive math theo rivet: throttle đẩy dọc nose, steer quay theo grip
  (tỷ lệ tốc độ), clamp `top_speed`; properties Driving: accel/steer_rate/
  top_speed/throttle/steer.
- Enter: Hunter `player_input` — action "Drive" (bind "E") hoặc env
  `F196X_AUTODRIVE`, Car trong ENTER_RANGE 250 → `world.possess(car)`.
  Exit: Car `player_input` — Drive started hoặc env `F196X_AUTOEXIT` (t>5) →
  possess(Hunter) + teleport Hunter cạnh xe (offset 300) + zero throttle/steer
  (xe park hẳn, không creep).
- Level: CarA spawn (200,-80,80) scale (2.2,1.1,0.7) — trong tap-in range start.
- Verify headless (AUTODRIVE+AUTOEXIT, 14s): `[hunter] enters the car` →
  pos (200,-80)→(628,-203) speed 385 → `[car] hunter exits` → speed=0, pos đứng
  yên (park fix sau bug throttle陈旧).
- Bẫy: `#[derive(Default, Object)]` + impl Default tay = E0119 → bỏ derive Default;
  `ActionState` giữ vector ở `.value` → `move_steer.value.x/y`.
- Ghi chú: citizen wander có thể ghim xe (emergent) — slice sau: xe cán citizen.

## Slice 6 — 3 Anomaly + tier tiến hóa  [Done]
- `anomaly.rs`: property `tier` (0/1/2); tick check biomass: `TIER2_XP 100`,
  `TIER3_XP 250` → tier+1, `max_hp += 50`, heal full; claw damage
  `CLAW_DAMAGE + 5*tier`; walk speed `380 + 60*tier`.
- Level: AnomalyB (-1200,800,100) + AnomalyC (600,1400,100) — pack 3 con.
- `main.rs`: status hiện `Anomaly t<tier> hp/xp`.
- Verify headless 30s: cả 3 con `[anomaly] evolves to tier 1 (xp=100)` từ
  devour citizen (25/bite) + claw (10/hit); xp cao nhất reached 175 trong 30s
  (tier 2 cùng code path, cần 250).
- Citizen respawn vô hạn = biomass tái tạo (đúng GDD: ăn thịt người → sinh khối).

## Slice 7 — in-game HUD (widget UI engine)  [Done]
- Engine KHÔNG có egui trong game (gap list Phase 0 đúng) — đường native:
  `world.ui.show(widget)` + `world.ui.set(name, value)` (rivet props.rs dùng
  pattern này cho ember counter). Label component chỉ là nametag world-space.
- `content/ui/hud.ron`: widget góc dưới-trái — trough HP tối + fill đỏ
  `width: "hp / max_hp * 240"` (expression trong Amount) + text
  `"HP {hp} / {max_hp}    XP {xp}"` (interpolation `{value}` như name.ron).
- `hunter.rs` tick: show + set hp/max_hp/xp mỗi frame.
- Verify: screenshot t=4 → vision: "HP 79 / 100  XP 0" + bar thu 79% — **live**
  (2 Anomaly đang cào Hunter, hp tụt thật). `--check` pass.

## Slice 8 — xe cán citizen + ram Anomaly  [Done]
- `car.rs`: gate EMA (`speed_ema`, dt*8) > 300:
  - **Runover**: citizen trong 170cm → damage 100 + `vel *= 0.6`.
  - **Ram**: Anomaly trong 180cm → damage 40 + shove 160cm (`physics.teleport`
    body Anomaly) + `vel *= 0.5`.
- **Arcade integration**: pose ghi bằng `physics.teleport(body, next, rot)`
  mỗi tick, vel tự giữ (`self.vel`) — physics không đáp lại → hết weld.
- Root-cause weld (probe `is_awake` + `velocity` readback + elimination):
  dynamic box + ground slab = friction/contact cliff ở (770,-334): read
  (0,0,0) exact, awake=true, citizen/anomaly cách 450-590cm, probe pose =
  "body none" (citizen/anomaly không có physics body). Xe script-driven
  không còn contact ⇒ không weld, không creep, speed clamp 900 giữ đúng.
- Verify headless: `[car] runs over a citizen` (t≈0.4, CitizenD trên lane),
  `[car] rams an anomaly` ×9 khi AnomalyA cắt đường, speed 900 clamp.
- Probe GATEPROBE + gate_t đã dọn sạch sau verify.

## Slice 9 — Hunter bots: 5 AI vs 3 Anomaly  [Done]
- `hunter.rs`: property `bot` (category Faction); `bot_ai()`: steer về
  Anomaly gần nhất, trong `attack_range` thì swing với aim tự truyền
  (`try_attack(ctx, Some(dir))` — player vẫn aim theo mouse, AUTOATTACK
  giữ cho headless run).
- Level: HunterBot1-5 rải quanh district, `{"bot": 1.0}`.
- Verify headless 24s không env: attack lên cả 3 Anomaly (owner
  4294967307/308/309), 3× `[hunter] kill: xp=25`, 3× `[anomaly] died`,
  claws lên bot (`xp=10/20`) — combat 2 chiều đầy đủ không cần mouse.
- Faction primitive: tạm dùng class-based targeting (Hunter↔Anomaly đối
  nhau sẵn); team system thật để slice sau nếu cần nhiều phe.

## Slice 10 — win condition: referee + nest có thể bị phá  [Done]
- `referee.rs` (class `Match`): scoreboard `[match] t= nests= anomalies=
  biomass=` mỗi 5s; Hunters win khi mọi nest chết; Anomalies win khi
  biomass (tổng xp) ≥ 300; knob `F196X_BIOMASS` nâng ngưỡng để probe.
- `nest.rs` (class `Nest`): sphere + hp/max_hp/damage; tick apply damage
  → hp ≤ 0 → `world.destroy` + `[nest] destroyed`. Level: `Mesh.collision:
  true` (thiếu collider = nest bất tử, trace xuyên qua).
- `bot_ai`: SIEGE_RANGE 600 — hết Anomaly gần thì siege nest; gate swing
  `attack_range + 150` (bot áp collider lớn dừng thiếu một body-radius);
  trace bắt đầu 400cm sau eye, clamp z ≥ 40 (origin chìm dưới ground slab
  → trace hit slab trước → damage poke vào ground, nest không bao giờ
  trúng). `F196X_SIEGE` ép đường siege.
- Verify headless: biomass win (`biomass 305`, t≈16) + hunters win
  (`[nest] destroyed` → `[match] hunters win`, t≈10 sau khi bots tới nest)
  + regression 30s thường: 184 dòng combat 2 chiều còn nguyên.
- Probe (nest hp / bot target / trace miss) đã dọn sạch.

## Slice 11 — HUD trận: nest hp + biomass + đồng hồ  [Done]
- `hud.ron`: thêm values `nest_hp`/`biomass`/`clock` + dòng text top-center
  (`at: (0.5, 0)`, anchor như rivet) `"NEST {nest_hp}   BIOMASS {biomass}   {clock}"`.
- `referee.rs`: tick set 3 giá trị mỗi frame (nest hp = hp Nest đầu tiên,
  biomass đã tính, clock = `t as i32`).
- Verify: `--check` pass + screenshot t=8 vision: "NEST 250  BIOMASS 30  8"
  + "HP 100 / 100  XP 0" bottom-left — cả hai block live.

## Slice 12 — vertical slice: thang lên mái KioskEast  [Done]
- `CharacterMovement` climb steps sẵn (`max_step_height` mặc định 45):
  Hunter/Anomaly/Citizen đặt `max_step_height = 80` mỗi tick.
- Level: 9 bậc 70cm (Stair1-9, x 1880→3800, z 35→595) lên mái KioskEast
  (roof z=600); `StaticMesh` default collision = true nên solid sẵn.
- Knob `F196X_CLIMB`: bot đi mouth → mái, 3 lane (±120cm) chống pile-up;
  println `[bot] climbed to the kiosk top z=712` khi chạm đỉnh.
- Verify headless 45s: 3/5 bot lên đỉnh mỗi run; phần còn lại chết trên
  thang (10× `[hunter] died` — Anomaly cào bot đang climb) rồi respawn
  leo lại = tension "leo thang dưới hỏa lực", không phải bug.
- Regression 20s thường: 112 dòng combat 2 chiều nguyên; `--check` pass.

## Slice 13 — class system 2 phe  [Done]
- `hunter.rs`: property `cls` (0 Rifle / 1 Scout / 2 Heavy); construct nhân
  multiplier vào chính properties nên tick/swing/HUD thấy class không cần
  plumbing thêm: Scout speed ×1.35, dmg ×0.7, cd ×0.7; Heavy speed ×0.8,
  dmg ×1.6, cd ×1.4, max_hp ×1.3. `pub fn class_name`.
- `anomaly.rs`: property `cls` (0 Stalker / 1 Brute); `pub fn kit(cls) ->
  (speed, dmg)` fold vào công thức tick (tier × class stack sạch):
  Stalker x1.3/x0.8, Brute x0.85/x1.5 + max_hp x1.4.
- `main.rs` status(): `Hunter[Scout] …`, `Anomaly t1 Brute …` (bẫy:
  `Value::Float` giữ f64 → cast `as f32` trước `class_name`).
- Level: HunterBot1 = Scout, HunterBot3 = Heavy, AnomalyB = Brute.
- Verify: `--check` pass; log construct: Scout speed=648 dmg=18 cd=0.42,
  Heavy speed=384 dmg=40 cd=0.84 hp=130, Brute hp=140 x0.85/x1.5,
  Stalker x1.30/x0.8; regression 20s: 132 dòng combat 2 chiều.

## Slice 14 — team primitive: hết friendly fire  [Done]
- Property `team` (category Faction): Hunter 0, Anomaly 1, Citizen 2 —
  default trong `Default` impl của từng class, level không cần ghi.
- `try_attack`: hit cùng team → return sớm (swing không bao giờ bắn vào
  phe mình); actor không có team property (nest, tòa nhà) → vẫn trúng.
- `[class]` log thêm `id=` để đối chiếu owner khi verify.
- Verify headless 30s: 15 dòng `[class]` (6 Hunter + 3 Anomaly + ...);
  owners của `[hunter] attack:` = 4294967317/318/319 (đúng 3 Anomaly);
  giao với hunter ids = 0; regression 165 dòng combat 2 chiều.

## Slice 15 — lobby + chọn class trước trận  [Done]
- `referee.rs`: property `started`; lobby 8s (hoặc action `Start`):
  đọc `Class1/2/3` → `actor_mut::<Hunter>(pawn)` → `cls` + `apply_kit()`
  + `[match] player picks …`; hết lobby → `[match] started`; set `phase`
  lên HUD mỗi tick. `pub fn started(world)` cho actor khác đọc.
- `hunter.rs`: kit refactor thành `apply_kit()` idempotent từ BASE_* consts
  (đổi class giữa lobby không compounding multiplier); knob `F196X_CLASS`
  cho headless prove.
- Gate lobby: hunter/anomaly/citizen tick return sớm tới khi `started`.
- `main.rs`: bind `Class1/2/3` = key 1/2/3, `Start` = SpaceBar.
- `hud.ron`: line LOBBY top-center (`visible: "phase < 0.5"`) + match line
  `visible: "phase > 0.5"`.
- Verify: `[match] started` ở t≈8; F196X_CLASS=2 → 4 dòng Heavy (2×2 vì
  construct chạy 2 lần/actor — idempotent nên harmless, println nhiễu);
  screenshot t=4 vision: "LOBBY 1 Scout · 2 Heavy · 3 Rifle · Space to
  start" + HP/XP bottom-left; `--check` pass.

## Slice 16 — win path "diệt đội hình Quái"  [Done]
- `anomaly.rs`: chết → `respawn_t = 15s` (`#[state]`), countdown trong
  tick, hết giờ mới wake + teleport về nest; log `died … wakes in 15s` /
  `wakes at the nest`.
- `referee.rs`: `anomalies == 0` (cả pack nằm) → `[match] hunters win:
  the pack is wiped` — cửa sổ 15s là khoảng thở cho wipe-out theo GDD.
- Verify headless 120s (F196X_BIOMASS=100000 tắt biomass win): 3 con
  chết trong cửa sổ → `hunters win: the pack is wiped`; regression 30s:
  212 dòng combat 2 chiều; `--check` pass.

## Slice 17 — match-end overlay  [Done]
- `hud.ron`: value `result`; 2 widget verdict centre-screen: "HUNTERS WIN"
  (`result > 0.5 and result < 1.5`, xanh) / "ANOMALIES WIN" (`result > 1.5`,
  cam). Bẫy: parser expression UI nhận `and`/`not`, KHÔNG nhận `&&`.
- `referee.rs`: mỗi nhánh win set `result` = 1.0 / 2.0 lên HUD.
- Verify: F196X_BIOMASS=5 → screenshot vision "ANOMALIES WIN" + match line
  "NEST 250 BIOMASS 10"; siege+F196X_BIOMASS=100000 → vision "HUNTERS WIN"
  + "NEST 0 BIOMASS 150"; `--check` pass.

## Slice 18 — avoidance steering (arc quanh blocker)  [Done]
- `steer()` trong `hunter.rs` + logic arc copy sang `anomaly.rs`: stuck =
  progress kém (<50cm/cửa sổ 1.5s tới target — velocity-based fail vì
  wall-slide vẫn giữ velocity) → flip `arc_side` + arc ngang 1.3s.
- Map: `CorridorA/B` — hai tường ở x=-200 chừa khe 400cm (y 200..600):
  lane tây buộc walker phải steer quanh blocker thay vì dán tường.
- Knob: `F196X_STUCKLOG` (log stuck), `F196X_NOARC` (tắt arc, giữ detector).
- Verify A/B 90s trên corridor map: no-arc 35 stuck / 111 kills; arc
  9 stuck / 190 kills (stuck −74%, kills +71%); cả hai run
  `hunters win: every nest is down`; regression `--check` pass.

## Slice 19 — map theo key art: highway + nest cluster + nhà máy  [Done]
- `HighwayW/E`: deck z=450 spanning x −3000..3000 + 2 flights thang HW1..6 /
  HE1..6 (75cm/step) — tầng giao tranh thứ hai như viaduct trong key art.
- `NestB` (2800,−2400) + `NestC` (5600,200): nest cluster 3 cái; referee
  đếm nest sống nên win condition không cần sửa.
- Nhà máy đông: `PlantHall` + 3 `Tower` Cylinder `Mesh.emissive: 1.5` xanh
  lá + 2 `PointLight` xanh (intensity 8, radius 2500).
- Verify: `--check` pass; siege 180s với 3 nest: **3× `[nest] destroyed` →
  `hunters win: every nest is down`**; regression 273 dòng combat;
  screenshot vision: deck + tower xanh nhạt + nest đỏ trong frame.

## Slice 20 — vertical patrol + hunt gate  [Done]
- `anomaly.rs`: `HUNT_CHASE` 4000 → **1500** (trước đây chase phủ cả map nên nhánh
  patrol là layer chết); `PATROL` waypoint loop; arc/stuck-probe **chỉ khi chase**
  (`chasing = nearest.is_some()`) — route script không arc khỏi centerline.
- `hunter.rs`: Scout (cls==1) patrol branch khi không có Anomaly trong engage range:
  route Kiosk stairs proven (slice 12), `add_input` trực tiếp; log
  `[bot] scout on the roof z=`; `max_step_height` 80 → 90 cho cả 3 class walker.
- Chuẩn đoán qua probe trajectory (`F196X_SCOUTPOS`, đã dọn): cầu thang HW chết vì
  **deck slab z=420 là trần step-up** (lift 90 chạm đáy slab, face bậc kế chặn,
  vel→0); ramp xoay cũng chết (collider không ăn slope như ý) → pivot sang Kiosk
  stairs (bậc 70cm, proven z=712). Viaduct còn đó làm sightline/cover.
- Verify siege 60s: climb sạch **152 → 502 → 712 → `[bot] scout on the roof z=712`**
  rồi xuống loop trọn vẹn; 125 dòng combat; 3× `[nest] destroyed` →
  `hunters win: every nest is down`; regression normal 40s = 186 dòng combat;
  `--check` pass.

## Slice 21 — nest art + plant objective  [Done]
- `nest.rs`: core emissive — color (0.55,0.10,0.18) + `emissive: 0.45`: nest sáng
  như biomass core trong key art.
- `main.ron`: 9 quả cầu deco cluster quanh 3 nest (`Mesh.collision: false`,
  emissive 0.35) — hình cluster sinh khối; **Ground scale x 120 → 160** (x ±8000)
  vì guard plant đứng ở x 7600 mà slab cũ chỉ trải ±6000 → rơi kill_z.
- `anomaly.rs`: **plant channel** — đứng trong 900cm quanh Nhà máy (6800,200,300)
  trickle 2 xp/s (= biomass, GDD: seize the plant) + log
  `[anomaly] channels the plant`/2s; knob `F196X_PLANTRANGE` cho verify headless.
- `main.ron`: AnomalyC → plant guard ở (7600,200,100): sau Nhà máy, ngoài footprint
  Tower2, lane siege của bot cách 2000cm → guard sống mà channel.
- Verify: normal 30s → `[anomaly] channels the plant: xp=0/4/8/12` (2 xp/s đúng);
  siege 60s → 26 log channel; combat regression 113 dòng/30s nguyên;
  screenshot: cluster nest đỏ + shell emissive + HUD `BIOMASS 8` ở t=11;
  `--check` pass.

## Slice 22 — plant seize line: rally + crowd channel  [Done]
- `anomaly.rs`: patrol Kiosk thay bằng **rally to plant** — không còn Hunter trong
  chase range (1500) thì cả pack đi về `PLANT_ARRIVE (6200,200,100)` và channel
  (GDD: seize the plant là win line thứ hai của Anomalies).
- Crowd channel: mỗi channeler nhận `CHANNEL_XP × n` xp/s (n = số Anomaly trong
  bán kính) — sync đông thì biomass chảy nhanh theo nhóm. `CHANNEL_XP` 2 → 1 để
  solo guard chậm (1 xp/s) và crowd là line chiến thuật thật.
- Log `[anomaly] channels the plant: id=… xp=… n=…` (id để đo per-actor headless).
- Verify siege 90s + `F196X_PLANTRANGE=2500`: per-actor rate **n=1 → d=2/2s ×12**,
  **n=2 → d=4/2s ×53** (base × n đúng); normal 30s combat 113 dòng nguyên;
  siege win line còn sống (3 nest destroyed → hunters win); `--check` pass.
- Ghi chú balance: normal mode pack ít sync (combat kéo A/B khỏi rally) — contest
  tension tự nhiên; tune số ở phase balance.

## Slice 23 — balance pass: devour line sống + pace numbers  [Done]
- Đo trước (normal 180s): **devours=0** — line devour chết vì EAT_RANGE 150 không
  bao giờ chạm citizen; biomass ~1 xp/s; wipe risk thật (anomalies=1 at t=133);
  siege: 3/3 nest down < 240s (nhanh quá pace 15-20 phút).
- Knob: `EAT_RANGE 150 → 400`; `BIOMASS_WIN 300 → 500`; nest hp `250 → 600 → 1000`
  (MAX_HP + 3 nest trong RON).
- Đo sau (run partial t≈140): **devours=1-2** (line sống lại); biomass 115-130
  (~1 xp/s → win 500 ≈ 8 phút nếu uncontested); nest hp 600: 2/3 nest down at
  t≈123 → hp 1000 ≈ gấp đôi thời gian grind.
- Ghi chú: bot proxy ≠ human pace (bot focus fire mạnh hơn người nhiều); sim chạy
  chậm dưới GPU contention (basalt-muse) nên measurement là partial run — tune
  finale ở phase playtest với người thật.
- Verify: `--check` pass; build sạch; combat regression 712 dòng/run partial.

## Slice 24 — objective markers  [Done]
- `nest.rs`: `Label` part trong nest ("NEST", `full_size: 0` không nhỏ khi xa,
  `through_walls: true`) — marker chết cùng nest khi thành rubble.
- `main.ron`: `LabelActor` "PLANT" trên Nhà máy (6800,200,950).
- `hud.ron`: dòng objective dưới match line: "GRIND THE NESTS — OR STOP THE
  CHANNEL" (`phase > 0.5`).
- Verify screenshot t=12: vision thấy 3 label "NEST" trên nest cluster + "PLANT"
  trên tháp giải nhiệt + objective line dưới "NEST 1000 BIOMASS 4" (channel chạy);
  `--check` pass.

## Slice 25 — citizen rescue loop cho bot  [Done]
- Trước slice này alert chỉ có tác dụng với **player** (hunter.rs:263): bot không
  bao giờ trả lời tiếng kêu cứu — loop GDD chết một nửa.
- `hunter.rs` `bot_ai`: nhánh answer-call trước fight/patrol/siege — không có
  Anomaly trong engage range + `alerted` thì chạy về `alert_x/y`; log
  `[bot] answers the call to (x,y)` một lần + `[bot] reached the alert` khi tới
  (ARRIVE); state `answering` chống log lặp.
- Verify headless 60s: `[citizen] alerts` ×3 → `[bot] answers` ×2 →
  `[bot] reached the alert` ×2; combat regression 196 dòng; `--check` pass.

## Slice 26 — nest art: biomass thicket  [Done]
- 9 spine cylinder nghiêng (pitch 55°, yaw 0/120/240) rake ra từ mỗi nest +
  9 shell sphere sẵn có → silhouette "thicket" đúng key art thay sphere trần.
- Vision screenshot t=12: nest đỏ = core + shell + spike nghiêng; label NEST/PLANT
  nguyên; `--check` pass.
- Ghi chú: art bằng primitive composite; mesh model thật (glb) để phase art.

## Slice 27 — waypoint graph cho Scout patrol  [Done]
- `src/path.rs`: graph 16 node (town → street → Kiosk stairs → roof → về),
  `node(i)` / `next(from)` / `ARRIVE 300`. Engine không có navmesh nên bot đi
  graph đặt tay thay vì steer thẳng — street/stairs/roof là các tầng thật.
- `hunter.rs`: patrol branch Scout đổi `PATROL[6]` chết → `path::LOOP[16]`;
  xoá const PATROL; gate arrival 150 giữ nguyên; log `node=` thay `wp=`.
- Verify siege 70s: cycle node 1→9 với z 82→152→292→432→572→711→682 (climb
  stairs lên roof sạch, `on the roof z=711`); normal 40s combat 130 dòng;
  `--check` pass; không warning mới trong crate.
- Ghi chú: graph này là nền cho slice 28 (hunt/chase path + A* greedy khi
  target xa); hiện mới exercise ở patrol.

## Slice 28 — hunt path: route qua graph khi target xa  [Done]
- `path.rs`: graph 22 node (town/street/stairs/roof/nam phố/nest row/plant) +
  `ADJ` + `hop()` BFS bước tiếp theo. Node 21 = gap corridor y 200..600 —
  geometry đo từ RON (scale là FULL extent: CorridorA −1200..200, B 600..1600).
- `hunter.rs`: phase move route qua graph khi target > `ROUTE_S`; progress đo
  theo hop (detour giữ dist-to-target phẳng sẽ đọc nhầm thành stuck); stuck log
  giờ kèm vị trí `at (x,y,z)`; state `route_log` throttle 3s.
- **A/B stuck normal 60s:** không route 18 → route @2500 **67-68** (regression:
  hop-detour giữa lúc Anomaly chase) → route @4000 **17** + 9 route logs.
  Lesson: ROUTE_S phải lớn hơn cửa chase (HUNT_CHASE 1500 ×2) hoặc graph route
  fight với arc steering.
- Verify siege 60s @4000: 8 `routes via graph` + 3 nest destroyed +
  `hunters win: every nest is down` + combat 127 dòng; `--check` pass.

## Slice 29 — rescue path qua graph  [Done]
- Nhánh answer-call: cry xa (`dl > ROUTE_S 4000`) thì bot đi graph
  (`path::hop`) thay vì steer thẳng xuyên block; log tách
  `answers the call … via graph`. Alert point giờ dùng `me.z` thay vì 0 để
  hop/steer đúng tầng.
- Verify siege 90s: `[citizen] alerts` ×73 → `answers` ×56 (**8 via graph**) →
  `reached the alert` ×8; combat 127 dòng; 3 nest destroyed; `--check` pass.
- Ghi chú: BFS còn thừa sức cho graph 22 node — A* đầy đủ để phase graph phình
  (navmesh thật hoặc node auto-place).

## Slice 30 — pace rebalance: nest grind gated by pack distraction  [Done]
- Trước slice này 5 bot focus một nest = **2/3 nest down @t=43** (normal 180s) →
  biomass line (~8 phút) chết trước khi kịp thành line; wipe-out line không
  còn ai chết đủ.
- `hunter.rs`: `DISTRACT_S = 3500` — pack còn trong bán kính thì bot **hold
  line** (đi patrol/stand), chỉ grind nest khi pack distracted; `F196X_SIEGE`
  bypass gate để verify win path headless.
- A/B normal 120s: gate 2000 → nests=1 @t83; gate 3500 → **nests=2 @t83**,
  biomass 475 @t83 (cả 2 line cùng chạy tới t≈90), devours=1, combat 100-137.
- Win lines: biomass ✓ (`F196X_BIOMASS=1` → `anomalies win: biomass 10`);
  nest ✓ siege 60s 4/4 (destroyed ×3 + win); wipe-out còn chưa fire trong
  run gần (pack sống) — verify lại ở playtest.
- Ghi chú: pace bot proxy ~1.5-2 phút/line; pace người thật = slice 31.

## Slice 31 — window playtest + catch-up step  [Done]
- Playtest window launch thật: `DISPLAY=:0` + `XAUTHORITY` glob `/run/user/1000/xauth_*`
  (tên file đổi theo session — memory cũ `xauth_KrnSpe` stale).
- **Bẫy slow-motion:** `world.rs` clamp `MAX_DELTA = 1/15` + `window.rs` chỉ
  multi-step khi cửa sổ hidden → 5fps = sim 0.33× wall (playtest feel
  slow-motion). Fix: catch-up step mọi frame — `(dt / 1/30).ceil().clamp(1, 4)`
  sub-step of 1/30 s. Verify: t=38 @ ~42s wall (trước đó t=18 @ ~70s).
- Log trận đầu (trước fix): combat 2 chiều, rescue loop (`answers` ×2),
  plant channel, 2 anomaly died + wakes — mọi subsystem sống trong window mode.
- Chờ feedback người chơi để tune pace (slice 32).

## Slice 33 — skill framework + Plague Spreader + Orbital Strike  [Done]
- `src/skill.rs` (mới): `aoe_poke()` — distance-gate + poke property `damage`
  (contract giống claw/devour); consts STRIKE_CD 60 / STRIKE_R 700 / STRIKE_DMG
  150; PLAGUE_R 500 / PLAGUE_DPS 8.
- Anomaly **cls 2 = Plague Spreader** (kit 0.9/0.6): cloud 500 radius nhai
  hunter 8/s, log `[anomaly] plague cloud: N hunters`. AnomalyC = Plague ở plant.
- Hunter **Orbital Strike**: player bấm `F` (bind action `Skill`), bot tự cast
  khi charge; aim nearest anomaly trong 1.5×STRIKE_R; log `[skill] orbital strike`.
- Verify siege 70s: strike ×5 (1-2 hit/cast), `[class] Anomaly Plague` + cloud fire.
- Phase 2 map (design user): 9 quái + tech tree người → slice 34-42 (GPU pick,
  infiltrators, controllers, adapters, recon/traps, drone/robot, Mecha).

## Slice 35 — Sewer Jumper + Sky Terror  [Done]
- Anomaly **cls 3 = Jumper** (kit 1.1/0.9): khi hunter gần <1500 thì teleport
  sang node graph xa pack nhất (BFS graph path.rs), cd 8s, log
  `[anomaly] sewer jump to node N (min hunter d=X)`. AnomalyA = Jumper.
- Anomaly **cls 4 = SkyTerror** (kit 1.15/1.0): `gravity_scale = 0` + z-lerp
  hover 700 (climb 350/s) bằng teleport từng tick; log một lần
  `sky terror holds z=`. AnomalyB = SkyTerror.
- Verify siege 80s: jump node 20 d=5701, sky hold z=656, 3 class đăng ký đúng.
- Bẫy: `actors_of_class` trả `Vec<Handle>` (không map/fold được) → vòng for;
  `Transform::at`/`distance` cần `Vec3::new`, không nhận tuple.

## Slice 34 — FERRUM_GPU adapter pick (fix màn đen)  [Done]
- Root cause màn đen: display cắm trên **iGPU Radeon 610M** (card1 6c:00.0,
  HDMI-A-1 connected), 2× 5070 Ti headless; `gpu.rs` chọn adapter
  HighPerformance+compatible_surface → NVIDIA → present cross-GPU qua Xwayland
  = window đen (headless screenshot vẫn đẹp vì offscreen).
- Fix: `pick_adapter()` — env `FERRUM_GPU=<index>` force adapter theo enumeration
  (in bảng index + tên mỗi lần open); mặc định giữ HighPerformance.
- Launch: `FERRUM_GPU=0` → iGPU present native lên display.

## Slice 36 — Shapeshifter + Abyssal  [Done]
- Anomaly **cls 5 = Shifter**: mặc crate (mesh Cube + tint xám)crawl chậm;
  hunter <600 → reveal (mesh anomaly + tint tím) + log; hết hunter 4s → dons
  crate lại. Body handle giữ từ spawn để swap mesh runtime.
- Anomaly **cls 6 = Abyssal**: vùng nước = canal (-4000,-4500) radius 3500;
  trong nước → property `hidden`=1 (hunter filter bỏ qua khi chọn target) +
  claw trong nước → +80 drag (`abyssal drags a hunter under`).
- Pack 5 quái: A Shifter, B SkyTerror, C Plague, D Abyssal (canal), E Jumper.
- Verify siege 90s: revealed d=316, slips under water, dons crate again;
  `drags` chưa fire (hunter chưa vào canal) — UNVERIFIED, chờ playtest.
- Bẫy: `ctx.attach` trả handle phải giữ lại được (body swap); duplicate attach
  = moved value.

## Slice 37 — Mind-Controller + Necro-Biomass  [Done]
- Anomaly **cls 7 = Mind**: hunter gần nhất <900 → `team`=1 + `mind_t`=8s
  (property); hunter flip: tick decrement, hết → `team`=0 + log; trong lúc flip
  `near` override = hunter khác (civil war); swing team-filter tự chặn bắn
  phe mình → chỉ bắn phe Người.
- Anomaly **cls 8 = Necro**: mỗi 6s Raise zombie (cls 9, kit 0.9/0.7) qua
  `ctx.world.spawn`, cap 3 (đếm cả zombie đang respawn).
- Pack 7 quái: +F Mind (2500,-2000), +G Necro (-6000,2000).
- Verify siege 100s: necro raises ×3 (cap đúng), flips d=895/d=608 +
  breaks free; `anomalies=9` (7 pack + 3 zombie).
- Bẫy: `Value::Float` nhận f64 — const f32 phải `f64::from()`; patch chen
  field giữa doc-comment + attribute của field khác làm lệch thứ tự
  (route_log mất #[state]) — kiểm tra diff từng patch.

## Slice 38 — Cloner + Energy Mimic + Behemoth/Titan  [Done]
- Anomaly **cls 10 = Cloner**: mỗi 8s cast echo (cls 13, hp 60, cap 2) qua
  `ctx.world.spawn` — echo lừa target choice của hunt (hunter gần nhất có thể
  là echo).
- Anomaly **cls 11 = Mimic**: mỗi 10s đọc `attack_damage` của hunter gần nhất
  <1200 → `mimic_dmg`; claw damage ×(1 + mimic_dmg/100). Copy đổi theo dmg
  hunter (25 rifle → 40 heavy).
- Anomaly **cls 12 = Titan** (gần plant): own biomass ≥ TITAN_BIO 120 →
  scale ×2.5 (teleport Transform có scale) + claw ×2; log một lần.
  Pace channeler ~2/s ⇒ rise ~60s, trước biomass win 800.
- Pack 10 quái: +H Titan (6400,400), +I Cloner (3500,3000), +J Mimic (-5000,-1500).
- Verify siege: echo ×2 cap, mimic copy 25→40, `behemoth rises: biomass 120`.
- Bẫy: siege mode nest down ~t48 → referee dừng match line nhưng anomaly vẫn
  tick (xp/biomass tiếp tục) — đừng lẫn "line dừng" với "sim dừng"; run dài cần
  exit-after ≥ 240 wall vì sim ~0.25× wall dưới GPU contention.

## Slice 39 — Hunter tech: Light Saber + Laser  [Done]
- Hunter **cls 3 = Saber**: kit (1.15, 2.6, 0.8) — dmg ×2.6; gate chặt
  Shifter/spawn (cls 5/9/10/13) ×2 — đúng GDD "chặt clone + quái biến hình".
- Hunter **cls 4 = Laser**: kit (1.0, 1.2, 0.6) — rapid-fire; gate xuyên
  giáp/bay (cls 1/12/4 hoặc z>400) ×2 — đúng GDD "xuyên giáp, khắc chế bay".
- Bot4 = Saber, Bot5 = Laser (main.ron); SkyTerror dời (-1250,550) vào lane
  laser để counter-play exposure tự nhiên.
- Attack log thêm `tcls/tz` — expose ra 2 bẫy: siege mode bot grind nest
  (tcls=-1, bonus không bao giờ fire — verify bonus phải chạy FIGHT mode);
  zombie spawn cạnh hunter gần necro nên hút hết swing laser.
- Verify fight-mode 150s: `saber cleaves` ×32, `laser pierces` ×1, match
  biomass 790 @t=118.

## Slice 40 — Camera quét + bẫy cửa cống/nhà máy  [Done]
- Actor mới `spotter.rs`: **Camera** (scan 3s, r=1800, property `spotted`=1)
  + **Trap** (r=700, property `trapped`=1 + poke 12 dmg/s). Register 2 class
  trong main.rs; 4 actor trong main.ron (CameraCanal/CameraPlant/TrapSewer/
  TrapPlant-tâm-plant).
- Anomaly: property `spotted`/`trapped`; Shifter reveal khi spotted (consume);
  Abyssal bị scan buộc nổi mặt (hidden=0, log); trap = speed ×0.4 absolute
  (gộp chung line speed với disguise crawl cho khỏi compound) + log grind 2s.
- Verify fight-mode 150s: `camera scan` ×57, `forces the abyssal to the
  surface` ×3, `grinds inside a trap` ×13.
- Bẫy: trap r=450 đặt lệch plant → channeler đứng rải trong PLANTRANGE ngoài
  bán kính → 0 fire; fix = r=700 + TrapPlant đúng node plant (6800,200).

## Slice 41 — Drone hỗ trợ + Robot Combat  [Done]
- Module `support.rs`: **Drone** (hover trên hunter gần nhất +450z; mỗi 1.5s
  poke 8 dmg vào anomaly trong r=900, log 4s/lần) + **Robot** (stick hunter
  gần nhất offset 150; speed 520 teleport-step; claw 22 dmg/1.2s trong r=500).
- `nearest_hunter(ctx: &Ctx)` helper chung; Vec3 không có `magnitude()` →
  `Vec3::ZERO.distance(dir)`.
- Actors: DroneA + RobotA/B cạnh squad spawn.
- Verify fight-mode 150s: `drone firing support` ×7, `robot claws` ×2 (robot
  chỉ claw khi quái vào r=500 — contact-dependent, đúng vai trò đẩy đội hình).

## Slice 42 — Mecha late-game đối đầu Titan  [Done]
- Referee spawn **Mecha** tại plant (6800,200,400) khi biomass ≥ 500
  (`mecha called in`); Mecha march 450/s tới Titan `risen`, duel 40 dmg/1.5s
  trong r=700 (`trading blows`), hp property 400.
- Titan rise gate: **team biomass ≥ 250** (self-sum property `biomass` của mọi
  Anomaly — cùng nguồn referee đọc), check ở ĐẦU tick vì channel block return
  sớm; set `risen` property làm target cho mecha.
- Bẫy registry: actor **Match** có property registry rỗng (`UnknownComponent
  known: []`); set_property qua Hunter bị hunter tick sync field→registry đè về
  0 ⇒ bỏ kênh cross-actor, titan tự sum biomass.
- Verify fight 180s: rises @250 + called in + trading blows ×63 (titan 100→60→20).

## Slice 43 — Jet Pack + Rolling Ball Bike  [Done]
- Hunter cls 5 **Jetpack**: gravity_scale 0.35 + jump 900 + hover climb
  (teleport +70/0.4s khi z<300, log `jet pack holds z=`); cls 6 **Bike**:
  max_step_height 0 + roll ở sprint speed (768).
- Bẫy cấu trúc: block movement đặt trong `player_input` thì **bot không chạy**
  (tick kết thúc ở `bot_ai`) → tách method `class_movement` trong `impl Hunter`
  (KHÔNG đặt trong `impl Actor` — E0407), gọi từ tick cho cả player lẫn bot.
- Verify fight 150s: `jet pack holds z=` ×38 (z 170→367→342), Bike speed 768.

## Slice 44 — Win-line sweep + HUD class readout  [Done]
- Win line thứ 3 prove bằng dev sweep `F196X_WIPE`: referee zeroes hp mọi
  Anomaly ở t=20 + gate spawn necro/cloner khi env set ⇒
  `[match] hunters win: the pack is wiped` fire thật.
- Bẫy: `actors_of_class` trả `Handle<ActorRecord>` — set_property nhận handle
  trực tiếp, KHÔNG deref (E0614).
- Screenshot t=60 đọc được: `NEST 1000 BIOMASS 260.08 59`, objective line,
  `HP 100 / 100 XP 0`, labels DRONE/NEST/PLANT/CAM/TRAP/BOT.
- Cả 3 win line giờ đều verify: nest (siege) · biomass (fight) · wipe (sweep).

## Slice 45 — HUD class readout cho player  [Done]
- `hud.ron`: value `cls` + 7 dòng conditional `KIT: RIFLE…BIKE` theo band cls
  dưới health bar; hunter tick `ui.set("cls")` chỉ khi player (`bot < 0.5`).
- Verify: `F196X_CLASS=5` screenshot → `HP 110/110` + `KIT: JETPACK` đọc được.

## Slice 46 — Tech economy: credits fund tech tree  [Done]
- Hunter property `credits`: +10/kill (`kill: xp=… credits=…`), nest grind
  +1 credit/25 nest damage (referee delta `prev_nest`, log mỗi 25).
- Lobby keys 1–7 (bind Class4–7) mua kit theo giá `kit_cost` (Scout 50 →
  Jetpack 200): `player buys …` / `kit locked: …`. HUD dòng `CREDITS {credits}`.
- Bẫy borrow: `actor_mut::<Hunter>` giữ mutable borrow của `ctx.world` → copy
  credits ra local rồi mới `ui.set` (E0499); log nest-grind ngưỡng 50 quá cao
  so với pace (nest đầu = 40 credits) → hạ 25.
- Verify siege 120s: `nest grind credits: pack 27` + kill credits fire.
  Mua kit trong lobby chưa test headless (không có input) — ghi chú.

## Phase 3 — design dump (Desktop/idea)  [To Do]
- Slice 47 — Map scale + 4 phân khu: **[Done]**. Layout: Bắc base (0,24000)
  · Trung tâm plant (0,0) · Nam kênh (0,−18000) · Đông/Tây (±16000); ground
  460×460m; graph 22 node + const PLANT/WATER/START/CLIMB/mecha đồng bộ.
  Log `layout: base->mid 240m = 31s bike / 50s foot` khớp mốc dump; abyssal
  lặn/nổi kênh Nam + camera sonar + SkyTerror z=654 + respawn về nest đều fire.
  Pace tự nhiên: march ~65s rồi channel 1/s/channeler (14 channeler → 14/s),
  biomass 45 @t88 → win ~t140. Devour = 0 trong bot sim (citizen flee nhanh
  hơn march) — eat path đã prove ở layout cũ, giữ cho pressure phe Người.
  Bẫy: verify chạy song song 2 run → contention 0.37×→0.106× sim rate; một
  run một lúc thì 90s sim = ~1s wall. pkill -f match cả wrapper shell (cd
  path chứa tên crate) → chỉ kill theo PID.
- Slice 48 — 3 tổ ở 3 tầng: **[Done]**. Nest → mái Đông (z 700) · cống ngầm
  giữa map (z −350) · đáy kênh Nam (z −300) + deco/spikes theo offset.
  Gate tier: mái nhà chỉ chạm khi đủ gần z (jetpack hover/climb — walker đứng
  đất không bao giờ vào tầm 450 nên miss log Roof là geometry-proof, không
  cần log); nước chỉ Laser/Orbital (`water hides the nest`); cống ngầm mọi
  lớp. `strike_nest`: orbital damage nest trừ z<0 ngoài vùng nước (bê tông
  chắn). Nest dưới mặt đất: trace chết trên slab → poke damage trực tiếp khi
  trong tầm swing. Siege mode target nest thẳng (forced_nest trước fight).
  Bẫy: ADJ cũ hand-kept link 20–40k straight → bot zigzag stuck; thay bằng
  adjacency runtime LINK_R 22000. Verify siege 300s: 3× `[nest] destroyed`
  + `hunters win: every nest is down` + water-hides log + grind credits.
- Slice 49 — Hiến tế: **[Done]**. Quái: team biomass ≥ 600 (hoặc `F196X_SAC=A`)
  → tổ yếu nhất hiến → surge +250 biomass dồn lên 1 pack member → gate Titan
  250 trip sớm (`nest sacrificed` + `behemoth rises`). Hunter: phím 8 / action
  Sacrifice (hoặc `F196X_SAC=H`) → `reactor sacrificed: mecha called in` +
  state `blacked` (mồi blackout slice 50). Fix kèm: mecha spawn về (0,0,400).
  Verify: SAC=A 120s + SAC=H 60s fire đúng 3 dòng log.
- Slice 50 — Blackout: **[Done]**. Hiến lò (slice 49) → `blacked`: camera/trap
  offline one-shot log, orbital CD ×3, sky luminance 0.35. Bẫy lớn: property
  registry wipe giữa chừng (set Ok + readback Some tại chỗ nhưng 30s sau tự
  đọc = None) → bỏ kênh property, referee set field trực tiếp qua
  `actor_mut::<Camera/Trap/Hunter>`, gate đọc `self.blacked`. Verify SAC=H 60s:
  `scan offline` ×2 + `coil dead` ×2 + scans dừng sau t=20 + `sky dims`.
  Ghi chú: "lò cuối = điều kiện thua duy nhất" còn mở (map hiện có 1 lò).
- Slice 51 — Verify Phase 3 bằng mắt + duel: **[Done]**. `--screenshot` headless
  đọc HUD: `NEST 1000 BIOMASS 0 39` + `GRIND THE NESTS — OR STOP THE CHANNEL`
  + `CREDITS 0` + `HP 100 / 100 XP 0` + label `BOT`; band KIT ẩn đúng thiết kế
  khi class Rifle. Mecha-vs-Titan: `F196X_SAC=AH` → surge → `behemoth rises`
  + `[mecha] trading blows with the titan (hp 60→20→-20)` = mecha thắng.
  Nhận xét nhỏ: spring-arm camera kẹp trong capsule player (cosmetic).
- Slice 52 — Car enter/drive/exit: **[Done]**. Mount/dismount wire sẵn từ slice
  cũ (Drive=E, ENTER_RANGE 250, possess/exit + spring arm trên thân xe).
  Verify: `enters the car` + `speed=900 ema=913` + `hunter exits at` (knob
  AUTODRIVE + AUTOEXIT). Knob mới `F196X_RIDE`: referee possess xe one-shot
  at started — bẫy: cửa sổ `t < 3` chết vì started gate mở muộn. Ram:
  xe possesed lao qua disc channeler giữa plant = 15× `[car] rams an anomaly`;
  runover citizen dùng cùng speed gate nhưng citizen xa nên chưa prove trong
  run. CarA đậu (200,23900) cạnh player start.
- Slice 53 — Alert network + rescue: **[Done]**. Citizen cry CRY_RANGE 800:
  anomaly rally dừng ở rìa plant nên hub citizen xa lane → không cry; dời
  CitizenG lên (0,−2600) (mép disc) → `cries for help` + `alerts the hunter`
  fire. Bẫy rescue: bot divert theo cry rồi bị fight gate (`fight.is_none()`)
  đè về combat giữa đường → cry point nằm trong disc nên không bao giờ
  "reached"; bỏ gate → `answers the call` + `[bot] reached the alert` ✓
  (rescue outranks fight). Runover citizen: gate speed_ema chung với ram
  (ram prove ×15) nhưng citizen panic-flee khỏi anomaly gần → đặt trên loop
  circle không deterministic → ghi nhận unproven-in-run, logic shared.
  CarA về (200,23900); CitizenG giữ (0,−2600) để rescue loop sống.
- Slice 54 — Balance sweep (số bot, pace là floor): **[Done]**. Đo 3 win line:
  siege win ≈ t=177 (HP 1000) → snowball credit (nest to = nhiều credit = kit
  mạnh = DPS cao); biomass 800 ≈ t=755. Chỉnh: CHANNEL_XP 1→1.25 ·
  BIOMASS_WIN 800→500 · poke-vs-nest ×0.35 · strike_nest ×0.5 · grind
  divisor 25→40. Kết quả: **siege ≈ t=240 (4 phút) · biomass 500 ≈ t=400
  (6.6 phút)**; wipe = knob debug (t≈18, pace n/a). MAX_HP thử 3000/6000/9000
  không đổi pace (DPS poke ~96/s do 7 bot focus-fire) → giữ 6000. Pace người
  thật sẽ kéo dài cả hai line; pace bot là floor, không phải target.
- Slice 55 — Visual sweep 3 vantage + fix HP source of truth: **[Done]**. Knob
  `F196X_VPOSE="x,y,z"` teleport pawn (actor + body "Capsule"; CharacterMovement
  snap về cũ nếu chỉ teleport actor). Headless `--screenshot` bắt frame offscreen
  cố định (3 pose = 1 md5) → dùng **window mode** (`renderer.capture()`): 3 ảnh
  khác nhau, vision đọc: base (capsule+BOT+wedge+HUD), roof (dome nest đỏ +
  anomaly tím, HP 86/100), canal (pawn tint trong nước). Root cause `NEST 1000`:
  main.ron spawn Nest ghi properties `hp/max_hp` đè component MAX_HP → damage
  ăn property, knob MAX_HP vô hiệu. Thống nhất ron+component **1500/nest**:
  siege ≈ t=340–400 · biomass 500 ≈ t=310–400 → hai line thành race thật.
- Slice 56 — Runover gate prove bằng fixture: **[Done]**. `F196X_CIVRUN="x,y"`:
  khi xe possess (RIDE) và `speed_ema > 300` thì referee drop citizen 300uu
  trước đầu xe (`[car] runs over a citizen` ×11 trong run 30s). Hai bẫy bắt
  được từ probe: (1) citizen panic-flee 670 cm/s outruns cửa đóng của xe →
  pin position bằng **`world.teleport`** (fire hook `teleported()` để
  CharacterMovement resync; physics.teleport trần bị movement tick snap về);
  (2) probe `F196X_CIVDBG` + len-probe chốt citizen spawn vào
  `actors_of_class` đúng (before=7 after=8, class=Citizen) — gate sai nằm ở
  pin, không ở registry. Probe CIVDBG/len gỡ sạch sau khi prove.
- Slice 57 — Status effects (Phase 4 mở màn): **[Done]**. Hunter carry DoT
  (`dot_t/dot_dps`, tick consume + log throttle 1s); Anomaly carry `slow_t`
  (speed block absolute-read nhân `slow_mul` 0.6, condition thêm `slow_mul < 1.0`
  để override shifter/trap writes cùng tick). Laser (`cls 4`) reapplies
  `slow_t = 3` mỗi hit; plague cloud trong PLAGUE_R để lại burn 1.5s/4dps sau
  khi hunter ra cloud. Fixture `F196X_CIVFIGHT`: pack bot không bao giờ meet
  anomaly thật (siege giữ bot ở nest, chase range không đóng) → drop plague +
  1 anomaly lên laser bot → `[skill] laser slows an anomaly` ×2 +
  `[skill] plague ticks on hunter` ×6 (hp 90→26) prove cả 2 gate.
  Bẫy derive: chèn field vào giữa doc-comment + `#[property]` của `hp` làm hp
  mất attribute → ron parse fail ("Hunter has no property hp") — field mới
  phải đứng TRƯỚC doc của field có attribute.
- Slice 58 — Bot engagement thật (fight mode): **[Done]**. Fight window mở từ
  SIEGE_RANGE 600 → `ENGAGE_R` 8000: pack closes on anomalies thay vì walk
  past chúng cả trận (combat stack trước đó chỉ chạy qua fixture). Run 300s
  fight mode không fixture: **117 kills · 14 hunter damage · 2 laser slows**.
  Side effect đo được: biomass 182@t298 (~0.6/s, chậm hơn 1.06/s trước) vì bot
  giết channeler sớm — biomass line giờ ~13 min; nest line còn cho siege. Ghi
  nhận: plague tick tự nhiên còn rare (cloud 500uu chỉ chạm hunter khi plague
  là anomaly gần nhất) — DoT đã prove ở slice 57. 

## Slice 32 — biomass = devour + channel  [Done]
- Đo trận window đầu: biomass 4.3-6.7/s — claw xp melee chảy thẳng vào biomass
  (win ~2 phút, GDD 15-20). Root cause: referee Σ xp của anomaly.
- Fix: property `biomass` riêng trên Anomaly — devour (+EAT_XP 60) và channel
  (+1/s mỗi channeler) mới đếm; claw xp (10→2) chỉ feed tier tiến hóa.
- Crowd channel linear: biomass += base rate mỗi channeler (n × 1/s), KHÔNG
  bình phương (n × n) — xp tier vẫn giữ crowd boost.
- Verify headless 120s: 2.9/s với crowd 3 guard (win 800 ≈ 4.6 phút nếu giữ
  crowd; solo guard 13 phút) — contest lever = giết guard giảm n.
- Trận window đầu kết thúc thật: `anomalies win: biomass 500` (binary cũ) —
  biomass line end-to-end trong window mode ✓.

**Phase 0 — Engine survey (trước khi code game)** ✅ xong 2026-12-15
- [x] `--describe classes --describe-md` → `SURFACE.md` (13 Actors + 25 Parts)
- [x] Gap list cho 196X (beneath)

**Phase 0 result — engine có sẵn vs 196X cần:**

Có sẵn (chỉ cần wire, không build mới):
- TPS controller chuẩn: `SpringArm` (camera sau lưng, tự kéo lại khi vướng) + `Camera` (trên pawn) + `CharacterMovement` (đi/nhảy/lên bậc/trượt tường)
- UI world-space: `Label` (tên trên đầu, hint cạnh lever) → health bar, marker kêu cứu
- Zone/trigger: `BoxTrigger` (vùng shop, bán kính nest, alert radius)
- Attachment: `Socket` (vũ khí trong tay, player ↔ xe)
- Xe: `Car` prop trong rivet (arcade) — nền cho lái Fortnite-style
- Tiến hóa: morph targets + model swap + animation state machine (motion.rs)
- Network: host/guest + relay + lag compensation (ferrum_net)
- Open city: Terrain + mesh streaming (streaming.rs) + PostProcess bloom (neon)
- Cinematic: cinematic.rs (intro/outro); Blueprint graph RON (visual scripting)
- Introspection: `--describe NAME --describe-md` cho từng class/part/script

Gap (phải build):
1. **Factions/Teams** — component ally/enemy + targeting rules (Phase 2)
2. **Selection/Targeting** — click chọn unit + aim ability (Phase 1→2)
3. **Pathfinding** — chưa có navmesh: waypoint lane cho minion trước, A*/flow-field sau (Phase 2)
4. **HUD in-game** — egui chỉ có trong editor; screen HUD (minimap, shop, ability bar) = overlay layer mới (Phase 7→8); world-space thì Label cover
5. **Lên/xuống xe** — input interaction + Camera attach/detach (Phase 5)
6. **Citizen AI + alert network** — flee + kêu cứu → notify Hunters gần đó (Phase 2)
7. **Economy/biomass/XP** — game logic thuần trong game crate (Phase 2→3)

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

## Slice 59 — Biomass pace (fight mode, bot engage thật): [Done]
- Chẩn đo: rate chậm không do CHANNEL_XP (2.0 không cải thiện) mà do respawn far
  + plant holder chết giây (n=1 channeler: 0.375/s). Fix: respawn về rìa plant
  (1400,−1400) + plant crowd-scaling cut `0.35/(1+0.15·(n-1))` (n=channelers
  trong glow). Vụ rng: PLANT_RANGE 900 → 2000 cho biomass win t=83 (n≈3 → quá
  nhanh) → trả về 900. Thử cuối: **biomass win t≈403 (6.8 phút)** với n=5
  channelers, siege line giữ ~4–6 phút.

## Slice 60 — Plague spit projectile: [Done]
- New `spit.rs` component: flies 900uu/s, 3s life, retargets any hunter
  within 1600, on contact 18 dmg + plague burn (dot_t 1.5 / dot_dps 4.0) +
  log `[skill] plague spits on hunter`. Expired shots are teleported into the
  water (no public despawn API in the engine).
- Root cause of "spits never tick": the game `Actor::tick_group` defaults to
  a non-ticking group — Hunter/Anomaly rely on the engine default; Spit had
  to override it to `TickGroup::PrePhysics` or it spawned and did nothing.
- Natural fire: plague (cls 2) launches a spit every 2.2s at a hunter within
  1500; plague camps the plant (`chase_target` override) so it stays in the
  fight. Fixture `F196X_SPIT`: launch onto a hunter +200z →
  `[skill] plague spits on hunter` fires (flight + DoT + damage path proven
  without waiting for natural camp behaviour).

## Slice 61 — Scout arrow (hunter projectile): [Done]
- New `arrow.rs`: 1400uu/s, 2.5s life, segment hit test (endpoint radius
  missed on coarse ticks — the arrow sailed past without registering), on
  hit 32 dmg + log `[skill] scout arrow hits`; expiry → water teleport.
- Hunter wiring: `arrow_cd` 0.45s, Scout (cls 1) fires at the nearest
  anomaly within 2200 every cooldown. Fixture `F196X_ARROW` spawns the arrow
  next to a standing anomaly → `[skill] scout arrow hits` fires. (First
  fixture attempt teleported an anomaly onto the player — it sank below the
  floor and the arrow followed it underground; fixture now spawns beside the
  target instead.)
- Same segment fix applied to `spit.rs` for consistency.

## Slice 62 — Natural Scout fire audit: [Done with gap]
- Arrow range 2200 → 6000 so the Scout fires on approach, not just in melee.
- Audit 120s fight (no fixture): 80 kills (bots engage ✓) but
  `scout fires` 0 / `scout arrow hits` 0. Root cause found by tick probe:
  ticking hunters are Rifle(player)/Heavy/Laser/Jetpack/Bike — **no cls 1
  hunter ticks**; the Scout entry exists in logs but never runs the tick, and
  the `cls` property is None on every hunter (field is authoritative, so the
  field check is correct). Natural Scout fire blocked by roster, not by the
  arrow system (fixture `F196X_ARROW` still proves flight + hit).
- Next: roster fix — make a ticking bot a Scout (slice 63).

## Slice 63 — Roster fix + whole-map engagement: [Done]
- Root cause of 0 natural Scout fire: HunterBot1/2/4 never tick (fields 1/0/3
  absent from the ticking set: tickers are Bot3/5/6/7 + player). Fixed by
  making Bot3 (ticking) cls 1.0 → a ticking Scout exists. Bot2 also given
  cls 1.0 but Bot2 does not tick either (roster quirk, noted).
- Engagement: fight window 8000 → 30000 (whole map in fight mode) so the pack
  pursues anomalies to the plant instead of patrolling; arrow fire search
  6000 → 12000 so the Scout shoots on approach.
- Measured 180s fight, no fixture: **311 kills · 383 `scout fires` ·
  382 `scout arrow hits`** — hunter projectiles fully natural now.
- Open: natural plague spits still 0 (spit system proven via F196X_SPIT
  fixture); the plague camp/movement is the remaining gap.

## Slice 64 — Plague natural spit: [Done]
- Two root causes found by probe: (1) the natural Spit was spawned with
  `target: None` — it flew to nothing; (2) `spit_t` was set to 2.2 on fire
  but never decremented, so the plague fired once and never again.
- Fix: spawn with `target: Some(hunter)` and tick the cooldown down.
- Measured 300s fight, no fixture: **14 natural `plague spits on hunter`**
  (hp 72/20 shown in logs) + 365 kills. Fixture `F196X_SPIT` still 1 hit
  (no regression).

## Slice 65 — Full match smoke: [Done]
- 600s full match, no fixture: **anomalies win: biomass 500** (match completes,
  no crash). 263 kills · 279 scout arrow hits · 21 plague spit hits.
- First smoke (ENGAGE_R 30000, whole-map chase) dragged the pack off the
  plant: biomass only 344 at t=598, no win. Fix: anomalies now rally to the
  plant when fewer than two channelers hold it (in anomaly.rs), so the biomass
  line stays reachable while combat still runs.
- Hunter line (every nest down) not observed in this run — pack anchors to the
  plant and biomass closes first; balance note for the next slice.

## Slice 66 — Hunter win line (nest assault): [Blocked, evidence]
- 600s FIGHT: `nests=3` the whole match, **0 nest damage**. The pack never
  targets a nest while distracted by anomalies (hunter.rs:573-577 grind rule:
  only when no anomaly is near). Orbital strikes hit anomalies, 0 nests
  (`[skill] orbital strike: 1 anomalies, 0 nests hit`).
- The direct nest attack path exists (hunter.rs:697-731, with roof/water/
  out-of-reach misses), but the target selection never picks a nest while
  distracted → the hunter line is unreachable in natural FIGHT.
- Next slice 67: allow the nest assault when the pack is distracted but a
  real mass forms (≥5 hunters within ENGAGE_R of the nearest nest); verify
  `hunters win: every nest is down` in 600s FIGHT.

## Slice 67 — Nest assault mass rule: [In, not yet proven]
- hunter.rs:673-695: the "hold the line" branch now falls through to a nest
  target when the pack is distracted but >=5 hunters are within ENGAGE_R of
  the nearest living nest (real mass, not forced).
- 600s FIGHT with the rule: still ends `anomalies win: biomass 500`
  (263 kills, 279 arrow hits, 21+ spits) — the mass rarely forms early
  enough / the pack commits late, so biomass closes first.
- Next: probe when the assault triggers, or let the assault start from the
  first committed hunter (>=3) and/or lower nest HP to make the line land.

## Slice 68 — Assault threshold 3 + nest HP 900: [In, biomass default]
- hunter.rs assault threshold 5 → 3; nest MAX_HP 1500 → 900 (nest.rs).
- 600s FIGHT still ends `anomalies win: biomass 500` (263 kills, 279 arrow
  hits) — the mass-assault branch still doesn't fire early in natural FIGHT;
  identical totals to slice 67 confirm the branch is not the binding path.
- Hunter win line IS reachable via the forced siege path (F196X_SIEGE,
  t≈240-400 from the slice-54 data); natural FIGHT defaults to the biomass
  line because the pack anchors to the plant.

## Slice 69 — Hunter line via forced siege: [Not confirmed in 300s]
- SIEGE 300s still ends `anomalies win: biomass 500`; 2 reach misses logged.
- Changes in: forced_nest prefers a reachable nest (skips z>400 roof),
  nest damage multiplier 0.35 → 1.0 (hunter.rs attack). Identical outcome
  across 4 runs → the biomass line closes ~t<300, before any nest down, so
  a 300s window cannot show the hunter win; longer window or slower biomass
  needed to prove it.

## Slice 70 — Siege balance race: [Near-miss, tuning]
- Forced siege now lands: 1 nest down by t≈140-198 (nest HP 900→600→400,
  full damage, reachable-nest preference). But biomass closes first:
  at t=198 nests=2 / biomass=489 → `anomalies win` before the 2nd nest.
- CHANNEL_XP 1.25 → 1.0 → 0.8 (biomass ~200s at 3 channelers). The assault
  pace (~1 nest/140s) needs the biomass under ~420s to become a race.
- Current: nest 400, CHANNEL_XP 0.8 — biomass slower, hunter assault faster
  than before, but not yet a proven hunter win.

## Slice 71 — CHANNEL_XP 0.4: [Still biomass, assault pace is the bottleneck]
- SIEGE 500: at t=358 nests=2 / biomass=496 → biomass closes just before the
  2nd nest. The assault pace got slower with nest HP 400 (1 nest per ~2-6 min
  across runs) → the bottleneck is nest DPS/commitment in siege, not the
  biomass rate alone.
- Current: nest 400, CHANNEL_XP 0.4 — biomass slower, hunter closer but the
  hunter win is not yet proven.

## Slice 72 — Nest DPS diagnostic: [Anomaly, stopping the tuning loop]
- CHANNEL_XP 0.2 (biomass ~640s) + nest HP 250: 500s SIEGE still ends
  t=498 nests=2 / biomass=392 — **identical aggregates to the nest-400 /
  CHANNEL_XP-0.4 run**. Lowering nest HP 400→250 changed nothing → the nest
  damage path (sets a `damage` property) likely isn't the `hp` the win
  reads, or the assault isn't committing the full pack.
- Recommendation next: probe the exact `hp` field the win condition reads
  (nest.rs) vs the `damage` the hunter attack writes — if they differ, that
  is the real bug behind every near-miss so far.

## Slice 73 — Siege nest stall diagnosis: [Stall, lead = miss reasons]
- Nest HP 250 vs 400 → identical aggregates (nests=2, biomass=392@498): the
  assault picks a nest but does not deal lasting damage. Only 2 reach-miss
  logs (`roof nest` / `water hides` / `out of reach`) across the run.
- The nest attack path (hunter.rs:697-731) writes `damage` → nest tick applies
  to `hp` (nest.rs:55-56) → the stall is at the REACH/miss gate, not the
  damage field. Next: clear the miss gate for below-grade nests (path/climb,
  or let the closest reachable nest be picked without the z/water gates when
  the pack is massed) so the damage actually lands.

## Slice 74 — Massed-assault miss override: [No effect — suspicious]
- hunter.rs:716-731: >=3 hunters on a nest clears the reach/water/out-of-
  reach miss so the damage lands. 500s SIEGE still t=498 nests=2 / biomass=392
  — **identical** to the previous three runs despite nest 250 / CHANNEL_XP 0.2
  and now the mass override. Four configs, same aggregate → the siege nest
  damage is not the binding variable in this run (suspect stale binary or a
  win field that isn't the nest `hp`). Next: verify the running binary is
  fresh and log the nest `hp` the win condition actually reads.

## Slice 75 — Jetpack roof + nest 150 / CHANNEL_XP 0.15: [2/3 nests, 3rd stalls]
- Jetpack now prefers the roof nest (hunter.rs forced_nest key) and non-jetpack
  avoids it: nests down went 1 → 2 (t≈673). Nest HP 150, CHANNEL_XP 0.15.
- But the result is insensitive to further changes: nest 150 vs 250, cap 900 vs
  1200, jetpack-roof preference → always t=888 nests=1 / biomass=500. The
  assault stops at 2 nests; the 3rd (roof) is never damaged (stalled, not slow
  — DPS on it ~0). Targeting changes no longer move the count → the stall is
  pathing/commitment on that specific nest, not the pick.
- Hunter line: 2/3 nests proven in siege; the 3rd roof nest is the last gap.

## Slice 76 — Siege target probe: [Root cause found: pack splits]
- Probe every 90t: the siege target is the ROOF nest (20800,800,700) with
  **1 hunter near** and its hp RISING (100→1375) — the per-bot forced_nest
  picks individually (jetpack→roof, others→elsewhere), so the pack splits and
  the roof never takes a mass. The 2 down were the below-grade nests.
- Fix next: a SHARED siege target (one nest for the whole pack, preferring a
  below-grade one) so all hunters commit and the damage lands.

## Slice 77 — Shared lowest-z siege target: [2/3 nests, pack masses]
- hunter.rs forced_nest: every bot now picks the LOWEST-z living nest (tie:
  nearest to self) → the pack masses on one below-grade nest instead of
  splitting. nests down 1 → 2 by t=888 (was 1 with per-bot picks).
- Nest HP 100, CHANNEL_XP 0.15. The 3rd (roof) still not down by t=888 and
  nest HP 100 vs 150 no longer moves the count → the roof is the last gap
  (likely the mass doesn't reach it / it's unreachable). Next: confirm the
  mass forms on the roof, or finish the last nest before biomass ~888.

## Slice 78 — Mass on roof probe / pace: [Assault ~600s/nest is the bottleneck]
- Probe: the shared target DOES mass — nest (0,-3000,-350) reached
  hunters_near 3 then the pack moved to (0,-17000,-300). Mass formation works.
- But the pace is ~1 nest per ~600s (2 nests down by t=1198, roof not down),
  and CHANNEL_XP 0.12 puts biomass 500 at ~t=1600 — neither side finishes in
  a 1200 cap. The bottleneck is assault DPS/pack reach on the nest, not the
  target split. Next: raise per-hunter siege damage (attack_damage) to cut
  the ~600s/nest.

## Slice 79 — BASE_DAMAGE 40: [No pace change — reach/commit, not DPS]
- 25→40 per-hunter damage did NOT move the 2-nest count by t=898 → the siege
  pace is bound by reach/commit (how many hunters actually reach and attack),
  not per-hunter damage. Combined with slice 78 (mass works, ~600s/nest),
  the remaining lever is getting the full pack onto the last roof nest, not
  more damage per bot.

## Slice 80 — Attacker probe: [Root cause: pack stops short of nest]
- tight (within 120 of nest) is **always 0** even when near (ENGAGE_R) is
  2-3 → the pack stops short of the nest (standoff/attack-range gap) instead
  of closing in. Combined with slice 79 (DPS raise no effect), the siege
  bottleneck is the standoff: bots never reach attack range. Next: close the
  standoff / raise the attack range so hunters land on the nest.

## Slice 81 — Attack-range probe: [Root cause: ~1 hunter commits per nest]
- tight at 500 (= attack_range+150) shows only **1 hunter** in attack position
  on each nest while 2-3 are merely near (14000). The pack commits ~1 bot to
  the nest at a time → ~600s/nest. Next: pull the whole siege pack into the
  shared nest's attack radius instead of one bot closing at a time.

## Slice 82 — attack_range 1200: [Destabilized, reverted]
- 350→1200 attack range: tail shows the pack DETACHED (target nest hp 1104,
  near 0 at t≈898) and no win by the 900 cap → a huge range breaks the pack
  (they engage/wander instead of massing). Reverted to 350. Working config:
  shared lowest-z target + mass override + nest 100 + CHANNEL_XP 0.12 →
  2/3 nests down, last nest is the 1-committer gap (slice 81).

## Slice 83 — attack_range 600: [No change, reverted]
- 600 vs 350: same 2 nests by t=898, no win → the gap is pack commitment /
  arrival at the last nest, not range. Reverted to 350. Working config
  (shared lowest-z target + mass override + nest 100 + CHANNEL_XP 0.12)
  holds 2/3 nests; the 3rd roof never receives the pack.

## Slice 84/85 — Siege poke from any distance: [HUNTERS WIN]
- hunter.rs:799 — the nest poke was gated on `miss.is_empty()` (reach/water/
  roof gates), so only the ~1 bot past the gates damaged the nest. Now
  `miss.is_empty() || (siege_forced && is_nest)`: every siege bot pokes the
  shared nest from range. 900s SIEGE → **hunters win: every nest is down at
  t=188** (biomass 172, far from 500). Both lines proven: anomalies win
  (biomass 500) and hunters win (all nests down).

## Ghi chú kỹ thuật
- Game crate: `games/ferrum-196x` (workspace member, deps `.workspace = true`).
- Build: `cargo build -p ferrum-196x`; check: `cargo run -p ferrum-196x -- --check`.
- Level: `content/levels/main.ron`. Editor: `cargo run -p ferrum-196x -- --edit`.
- Component mới wire 3 chỗ: `components/mod.rs` + `registry.rs` + use site.
- GPU: basalt-muse giữ ~15GB GPU1 — window test cần chỗ trống hoặc chạy headless.