# Script

Một script là một lớp actor viết bằng văn bản, giống vai trò của Blueprint trong Unreal. Màn chơi dùng nó như mọi lớp khác, và khi file được lưu lại thì game đang chạy đổi theo ngay, không cần biên dịch.

Ngôn ngữ là [Rhai](https://rhai.rs/book). Trang này liệt kê những gì engine thêm vào.

## Ví dụ đầu tiên

`content/scripts/coin.rhai`:

```rhai
// Đồng xu xoay trong không khí, chờ người chơi nhặt.

// Độ mỗi giây.
let speed = limited(90.0, 0.0, 720.0);
let taken = sound("sounds/ember_taken.ron");

fn construct() {
    this.add("BoxTrigger", "Trigger", #{ half_extent: vec3(40, 40, 40) });
    this.add("StaticMesh", "Mesh", #{
        mesh: "Cylinder", color: color(1, 0.7, 0.2), metallic: 1, roughness: 0.2,
        collision: false, scale: vec3(0.5, 0.5, 0.06), rotation: rotator(90, 0, 0),
    });
}

fn tick(dt) {
    this.rotation.yaw += this.speed * dt;
}

fn begin_overlap(other) {
    if other.is_player {
        play_sound(this.taken, this.location);
        this.destroy();
    }
}
```

Trong file màn chơi:

```text
(class: "scripts/coin.rhai", name: "Coin1", location: (300, 0, 90), properties: {"speed": 180, "Mesh.color": (0.8, 0.8, 0.9)}),
```

Đơn vị giống mọi chỗ khác trong engine: xentimét, độ, X về trước, Y sang phải, Z lên trên.

Muốn xem một lớp có gì, kể cả lớp viết bằng Rust:

```bash
rivet --describe scripts/coin.rhai   # hoặc StaticMesh, Gate…
rivet --describe classes             # mọi lớp và bộ phận
rivet --describe functions           # mọi hàm, kèm kiểu dữ liệu
```

## Thuộc tính

`let` ở đầu file, ngoài mọi hàm, là một thuộc tính. Mỗi actor có giá trị riêng, màn chơi và editor đặt được. Chú thích ngay phía trên là phần giải thích của nó.

```rhai
// Cửa trượt.

// Giây để mở hết.
let duration = limited(1.5, 0.1, 30.0);
let is_open = false;
let title = "Cửa kho";
let tint = color(1, 0.8, 0.6);
let look = mesh("models/crate.ron");
// Tên bắt đầu bằng _ thì không ai ngoài script này đặt được.
let _progress = 0.0;
// Danh sách và bảng cũng nhớ được, nhưng màn chơi không đặt được.
let visitors = [];

const CLOSED = 0.0;

fn construct() {
    this.add("StaticMesh", "Mesh", #{ mesh: this.look, tint: this.tint, movable: true });
}
```

- `limited(giá trị, thấp nhất, cao nhất)` giới hạn một số.
- `mesh` `material` `motion` `clip` `effect` `terrain` `sound` `widget` `font` `level` `class` nói rằng dòng chữ là tên một file (hay một lớp). File được nạp và kiểm tra cùng màn chơi, nên sai tên là biết ngay, ví dụ `mesh("models/crate.ron")`, `material("materials/wood.ron")`, `effect("effects/land.ron")`, `clip("models/robot.ron#Wave")`.
- Kết quả của một hàm phải được giữ trong biến rồi mới sửa được: `let sun = actor("Sun"); sun.Light.intensity = 3;`.
- `1` là số nguyên, `1.0` là số thực. `1 / 2` bằng 0. Một thuộc tính bắt đầu bằng số thực thì luôn là số thực.
- `const` là hằng số chung cho mọi actor.

## Sự kiện

Engine gọi các hàm này nếu script có. Trong đó `this` là actor đang chạy.

| Hàm | Khi nào |
|---|---|
| `construct()` | Dựng actor. Chỉ nên thêm bộ phận ở đây: hàm này chạy lại khi file được sửa, và khi actor ở xa thức dậy |
| `begin_play()` | Game bắt đầu, hoặc actor vừa xuất hiện |
| `tick(dt)` | Mỗi khung hình, trước vật lý. `dt` là số giây đã trôi qua |
| `late_tick(dt)` | Mỗi khung hình, sau vật lý, hợp cho camera. Chỉ dùng một trong hai |
| `player_input(dt)` | Mỗi khung hình, nếu actor này đang được người chơi điều khiển |
| `begin_overlap(other)` `end_overlap(other)` | Có ai chạm vào, có ai rời đi. Người rời đi có thể vừa biến mất, lúc đó `other.is_alive` là sai |
| `animation_event(name)` | Hoạt ảnh tới một mốc đã đánh dấu |
| `arrived()` `gave_up()` | Đã tới nơi `walk_to` bảo tới, hoặc không có đường tới đó |
| `joint_broke(joint)` | Một [khớp nối](#khớp-nối-dây-và-lò-xo) giữ nó vừa đứt. `joint` là actor có khớp nối đó |
| `teleported()` | Vừa bị đưa đi chỗ khác |
| `end_play()` | Sắp biến mất |

Các hàm khác thì tự đặt tên và gọi như `this.open_a_little(0.1)`.

## Actor

`this`, `other`, `player()` và những gì `spawn` trả về đều là actor.

| Đọc và ghi | |
|---|---|
| `.location` `.rotation` `.scale` | Vị trí, hướng (`.pitch .yaw .roll`), độ lớn |
| `.velocity` | Vận tốc, cm/s. Ghi được với vật có vật lý và nhân vật biết đi |
| `.visible` | Hiện hay ẩn mọi thứ nhìn thấy được của nó: hình, đèn, hiệu ứng, nhãn. Vật bị ẩn vẫn chắn đường. Từng bộ phận cũng có `.visible` riêng |
| `.wake_distance` | Người chơi phải gần tới đâu thì actor này mới có mặt, trong [màn chơi lớn](#màn-chơi-lớn) |
| `.speed`, `.is_open`… | Thuộc tính của chính lớp đó, kể cả lớp viết bằng Rust |

| Chỉ đọc | |
|---|---|
| `.forward` `.right` `.up` | Ba hướng của nó |
| `.name` `.class` | Tên và lớp |
| `.is_alive` `.is_player` `.is_falling` `.is_walking` | Còn tồn tại, là người chơi, đang rơi, đang [tự đi tới đâu đó](#tự-tìm-đường) |

| Hàm | |
|---|---|
| `.add(lớp, tên)` `.add(lớp, tên, #{…})` | Thêm một bộ phận, xem dưới |
| `.destroy()` | Biến mất vào cuối khung hình |
| `.teleport(vị trí)` `.teleport(vị trí, hướng)` | Đi thẳng tới đó, không đẩy những gì ở giữa |
| `.distance(actor hoặc vị trí)` | Khoảng cách |
| `.send("hàm")` `.send("hàm", a)` `.send("hàm", a, b)` | Gọi hàm của actor khác và nhận câu trả lời |
| `.after(giây, "hàm")` `.every(giây, "hàm")` | Gọi hàm sau một lúc, hoặc đều đặn. Trả về một hẹn giờ có `.stop()` |
| `.move(hướng)` `.jump()` | Cho actor có bộ phận `CharacterMovement` |
| `.push(lực)` `.push(lực, vị trí)` | Đẩy một vật có vật lý, kg·cm/s. Đẩy lệch tâm thì vật xoay theo |
| `.possess()` | Người chơi điều khiển actor này |
| `.play_sound(file)` | Âm thanh đi theo actor |

```rhai
// Công tắc: ai đạp lên thì cổng mở, ba giây sau đóng lại.

// Tên của actor sẽ nhận lời nhắn.
let target = "Door1";
let _is_down = false;

fn construct() {
    this.add("BoxTrigger", "Trigger", #{ half_extent: vec3(60, 60, 30), location: vec3(0, 0, 30) });
    this.add("StaticMesh", "Plate", #{ scale: vec3(1.2, 1.2, 0.08), collision: false });
}

fn begin_overlap(other) {
    if this._is_down { return; }
    this._is_down = true;
    this.Plate.location.z = -4;
    this.tell("open");
    this.after(3, "let_go");
}

fn let_go() {
    this._is_down = false;
    this.Plate.location.z = 0;
    this.tell("close");
}

fn tell(what) {
    let door = actor(this.target);
    if door != () { door.send(what); }
}
```

## Bộ phận

`this.add("StaticMesh", "Mesh", #{…})` thêm một bộ phận tên `Mesh`, từ đó dùng được `this.Mesh`. Trong `#{…}` là thuộc tính của bộ phận, cộng với `location`, `rotation`, `scale` tính từ bộ phận mà nó gắn vào, và `parent: this.Arm` nếu không gắn vào bộ phận đầu tiên.

Các loại: `StaticMesh` `SkeletalMesh` `Socket` `BoxTrigger` `Capsule` `CharacterMovement` `SpringArm` `Camera` `PointLight` `SpotLight` `Particles` `Speaker` `Label` `PhysicsConstraint` `Scene`…

| | |
|---|---|
| `.location` `.rotation` `.scale` | Tính từ bộ phận mà nó gắn vào |
| `.world_location` `.world_rotation` | Tính trong cả màn chơi |
| `.tint`, `.intensity`, `.active`… | Thuộc tính của bộ phận |
| `.play_sound(file)` | Âm thanh đi theo bộ phận |
| `.restart()` | `Particles`, `Speaker`: chạy lại từ đầu |
| `.play(clip)` `.play(clip, khớp, giây)` | `SkeletalMesh`: diễn một động tác, có thể chỉ từ một khớp trở đi |
| `.turn(khớp, hướng)` | `SkeletalMesh`: xoay thêm một khớp, như đầu nhìn theo ai đó |
| `.set(tên, giá trị)` | `SkeletalMesh`: tham số cho file chuyển động. `Label`: giá trị cho giao diện |
| `.motion_state()` | `SkeletalMesh`: đang ở trạng thái nào |
| `.joint_position` | `PhysicsConstraint`: bản lề đã xoay bao nhiêu độ, thanh trượt đã đi hay dây đang dài bao nhiêu xentimét. `()` khi nó không giữ gì |

## Khớp nối, dây và lò xo

`PhysicsConstraint` buộc hai actor vào nhau: cánh cửa vào khung, đèn vào trần, các tấm ván của một cây cầu. Ít nhất một trong hai phải để vật lý di chuyển (`simulate_physics` của `StaticMesh`). Nó vừa là một actor đặt được trong màn chơi (bộ phận tên `Constraint`), vừa là một bộ phận thêm được vào actor khác. Vị trí của nó là chỗ có bản lề, cái móc hay đầu dây.

| `kind` | Hai vật còn làm được gì |
|---|---|
| `hinge` | Xoay quanh trục Z của khớp, như cánh cửa, bánh xe |
| `ball` | Xoay mọi hướng, như đèn trên móc. `upper_limit` là nghiêng được bao nhiêu độ |
| `slider` | Trượt dọc trục X của khớp, như ngăn kéo |
| `fixed` | Dính cứng, cho tới khi đứt |
| `rope` | Đi đâu cũng được trong tầm dài của dây |
| `spring` | Như dây, nhưng kéo và đẩy để trở về chiều dài của nó |

- `actor1` là tên vật bị giữ, để trống thì là chính actor có khớp nối. `actor2` là tên vật giữ nó, để trống thì là một chỗ không bao giờ di chuyển.
- `limited` bật `lower_limit` và `upper_limit` (độ hoặc xentimét, tính từ lúc đầu).
- `stiffness` kéo khớp về `target`: 40 thì đung đưa chừng một giây một lần. `damping` hãm lại; cửa tự khép không đung đưa nếu nó bằng `2 * sqrt(stiffness)`. `speed` làm bản lề quay đều hay thanh trượt chạy đều, `max_force` là sức mạnh nhất của nó.
- `break_force` là lực làm nó đứt (niutơn, vật treo yên kéo 10 N mỗi kg). `enabled = false` là thả ra, bật lại thì nó giữ hai vật đúng như lúc đó.
- Dây và lò xo tự vẽ mình: `length`, `thickness`, `material`, `color`. Dây chùng thì võng xuống.

```ron
(class: "StaticMeshActor", name: "Door", location: (50, 0, 110), scale: (1, 0.06, 2.1),
    properties: {"Mesh.movable": true, "Mesh.simulate_physics": true, "Mesh.mass_kg": 20.0}),
(class: "PhysicsConstraint", name: "Hinge", location: (0, 0, 110), properties: {
    "Constraint.kind": "hinge", "Constraint.actor1": "Door", "Constraint.limited": true,
    "Constraint.lower_limit": -100.0, "Constraint.upper_limit": 100.0,
    "Constraint.stiffness": 6.0, "Constraint.damping": 5.0,
}),
```

```rhai
// Lồng đèn treo trên dây. Ai đi qua chạm phải thì nó đung đưa, kéo mạnh thì đứt.

let length = limited(120.0, 20.0, 500.0);

fn construct() {
    this.add("StaticMesh", "Paper", #{ mesh: "Sphere", scale: 0.35, movable: true, simulate_physics: true, mass_kg: 2.0 });
    this.add("PointLight", "Light", #{ color: color(1, 0.6, 0.25), intensity: 6.0, attenuation_radius: 600.0 });
    this.add("PhysicsConstraint", "Rope", #{
        kind: "rope", location: vec3(0, 0, this.length), offset: vec3(0, 0, 17), damping: 0.2,
        color: color(0.2, 0.12, 0.08), break_force: 400.0,
    });
}

fn joint_broke(joint) {
    this.Light.intensity = 1.0;
}
```

## Tự tìm đường

Actor có `Capsule` và `CharacterMovement` tự đi được tới bất cứ đâu có đường. Không phải chuẩn bị gì cho màn chơi: engine nhìn mặt đất khi có người cần đi qua, và nhìn lại khi có gì thay đổi.

| | |
|---|---|
| `.walk_to(đích)` `.walk_to(đích, cách)` | Đi tới một vị trí hoặc một actor, dừng khi quãng đường còn lại dưới `cách` xentimét. Xong thì gọi `arrived()`, không có đường thì tới chỗ gần nhất rồi gọi `gave_up()` |
| `.follow(actor)` `.follow(actor, cách)` | Đi theo ai đó mãi, cách họ chừng 200 cm nếu không nói gì |
| `.stop_walking()` | Đứng lại, không gọi hàm nào |
| `.path_to(đích)` | Danh sách các góc rẽ, hoặc `()` nếu không có đường |
| `.can_reach(đích)` | Có đường tới đó không |
| `.random_place(bán kính)` | Một chỗ bất kỳ đi tới được trong bấy nhiêu xentimét đường đi, hoặc `()` |
| `.place_away_from(đích, bán kính)` `.place_away_from(đích, bán kính, nhà, xa nhất)` | Chỗ để chạy trốn, hoặc `()`. Có `nhà` thì không bao giờ đi xa nhà quá `xa nhất` xentimét |
| `.sees(actor)` `.sees(actor, góc)` | Không có gì che giữa mắt nó và actor kia, và actor kia ở trong góc nhìn phía trước (tính bằng độ, từ mép này sang mép kia) |

- Đi nhanh hay chậm là do `max_walk_speed`, leo bậc cao tới đâu là do `max_step_height`, dốc tới đâu là do `walkable_floor_angle`, dám nhảy xuống từ độ cao nào là do `max_drop` của `CharacterMovement`. Nó không tự nhảy qua khoảng trống.
- Gọi `walk_to` nhiều lần với cùng một đích không sao cả. Đích là một actor đang chạy thì đường đi tự đổi theo.
- Vật có vật lý nằm yên được đi vòng, hoặc đẩy đi nếu không còn đường nào khác. Những người cùng đang đi thì tránh nhau và xếp hàng qua cửa hẹp.
- Khi script gọi `.move(…)` trong khung hình nào thì khung hình đó nghe theo script.

```rhai
// Người gác: đi loanh quanh, thấy người chơi thì đuổi theo, bắt được hay mất dấu thì thôi.

// Nhìn được bao xa.
let sight = limited(1500.0, 0.0, 10000.0);
let _is_hunting = false;

fn construct() {
    this.add("Capsule", "Body");
    this.add("StaticMesh", "Mesh", #{ mesh: "Capsule", scale: vec3(0.84, 0.84, 1.92), collision: false });
    this.add("CharacterMovement", "Walk", #{ orient_rotation_to_movement: true });
}

fn begin_play() {
    this.wander();
    this.every(0.3, "look_around");
}

fn wander() {
    this._is_hunting = false;
    this.Walk.max_walk_speed = 200;
    let place = this.random_place(1500);
    if place != () { this.walk_to(place); }
}

fn look_around() {
    let guest = player();
    if guest == () || this.distance(guest) > this.sight || !this.sees(guest, 140) { return; }
    this._is_hunting = true;
    this.Walk.max_walk_speed = 550;
    this.walk_to(guest, 120);
}

fn arrived() {
    if this._is_hunting { print("Bắt được rồi!"); }
    this.after(2, "wander");
}

fn gave_up() {
    this.after(1, "wander");
}
```

## Thế giới

| | |
|---|---|
| `player()` | Actor của người chơi, hoặc `()` nếu không có. Nếu có nhiều người thì là người gần actor này nhất. Ở máy chủ, người chơi đã có mặt lúc `begin_play` |
| `actor("Tên")` | Tìm theo tên, hoặc `()` |
| `actors()` `actors("lớp")` `count("lớp")` | Tất cả, theo lớp, đếm |
| `nearest("lớp", vị trí)` | Actor gần nhất, hoặc `()` |
| `spawn("lớp", vị trí)` `spawn("lớp", vị trí, #{…})` | Tạo actor. Trong `#{…}`: `name`, `rotation`, `scale`, thuộc tính, và `Mesh: #{ tint: … }` cho bộ phận |
| `spawn_effect(file, vị trí)` `spawn_effect(file, vị trí, hướng)` | Hiệu ứng tự biến mất khi xong |
| `trace(từ, đến)` | Vật đầu tiên trên đường thẳng: `.location` `.normal` `.distance` `.actor` `.surface`, hoặc `()` |
| `ground(vị trí)` | Độ cao mặt đất, hoặc `()` nếu không có địa hình |
| `play_sound(file, vị trí)` `play_sound_everywhere(file)` | Trả về âm thanh có `.volume` (dB) `.pitch` `.is_playing` `.stop()` |
| `play_music(file)` `music_intensity(0…1)` | Nhạc nền, và phần nào của nó được nghe |
| `time()` | Giây kể từ đầu màn |
| `random()` `random(a, b)` `pick(danh sách)` | Ngẫu nhiên, nhưng mỗi lần chơi lại đều giống nhau, nên kiểm thử được |

```rhai
// Cứ hai giây thả một cái thùng xuống, nhiều nhất năm cái.
let kinds = ["models/crate.ron", "models/barrel.ron"];
let _boxes = [];

fn begin_play() {
    this.every(2, "drop");
}

fn drop() {
    this._boxes = this._boxes.filter(|box| box.is_alive);
    if this._boxes.len() >= 5 { return; }
    let place = this.location + vec3(random(-100, 100), random(-100, 100), 400);
    this._boxes.push(spawn("StaticMeshActor", place, #{
        rotation: rotator(0, random(0, 360), 0),
        Mesh: #{ mesh: pick(this.kinds), simulate_physics: true, mass_kg: 20 },
    }));
}
```

## Người chơi, nút bấm, giao diện

| | |
|---|---|
| `pressed("Jump")` `held("Jump")` `released("Jump")` | Vừa nhấn, đang giữ, vừa thả. Tên là tên hành động của game |
| `axis("Move")` | Giá trị của cần gạt hoặc chuột, là một vectơ |
| `aim()` `set_aim(hướng)` `turn_aim(yaw, pitch)` | Hướng nhìn của người chơi |
| `view()` | Camera: `.location` `.rotation` `.field_of_view` |
| `ui_show(file)` `ui_hide(file)` | Hiện, ẩn một giao diện |
| `ui_set("tên", giá trị)` `ui_get("tên")` | Giá trị mà giao diện dùng |
| `ui_called("tên")` | Người chơi vừa bấm nút gọi tên này |
| `open_level(file)` `restart_level()` `quit()` | |

```rhai
// Nhân vật người chơi đơn giản nhất: một viên nhộng biết đi, nhìn từ sau lưng.
fn construct() {
    this.add("Capsule", "Body");
    this.add("StaticMesh", "Mesh", #{ mesh: "Capsule", scale: vec3(0.84, 0.84, 1.92), collision: false });
    this.add("CharacterMovement", "Walk");
    this.add("SpringArm", "Arm", #{ target_arm_length: 350, location: vec3(0, 0, 60) });
    this.add("Camera", "Camera", #{ parent: this.Arm });
}

fn player_input(dt) {
    let look = axis("Look");
    turn_aim(look.x, look.y);
    this.Arm.world_rotation = aim();
    let ahead = rotator(0, aim().yaw, 0);
    let stick = axis("Move");
    this.move(ahead.forward * stick.y + ahead.right * stick.x);
    if pressed("Jump") { this.jump(); }
}
```

## Lưu game

Phím F6 lưu nhanh, F7 chơi tiếp từ đó. Bản lưu giữ cả màn chơi giữa chừng: vị trí, thuộc tính, bộ phận, vận tốc, hẹn giờ, ai đang đi đâu, nhạc và giao diện. Script không phải làm gì: mọi thuộc tính đều được lưu, kể cả tên bắt đầu bằng `_`, và thuộc tính đang giữ một actor, một bộ phận, một hẹn giờ hay một âm thanh thì khi chơi tiếp vẫn chỉ đúng vào nó.

| | |
|---|---|
| `save_game("tên")` `load_game("tên")` | Lưu, chơi tiếp. Việc này xảy ra ở cuối khung hình. Tên chỉ gồm chữ, số, `-` và `_`; phím F6 và F7 dùng tên `quick` |
| `has_saved_game("tên")` `delete_saved_game("tên")` | |
| `remember("tên", giá trị)` | Nhớ một số, một dòng chữ hay đúng/sai mãi mãi, dù chơi màn nào hay chơi lại từ đầu: kỷ lục, màn đã mở |
| `recall("tên")` `recall("tên", nếu chưa có)` `forget("tên")` | |

- Khi chơi tiếp, màn chơi bắt đầu lại như thường: `begin_play` chạy trước, rồi mọi thứ mới trở về như lúc lưu. Vì vậy đừng để `begin_play` làm chuyện không đảo lại được, như `remember`.
- Sửa màn chơi hay script rồi vẫn mở được bản lưu cũ: mọi thứ được tìm theo tên, cái gì không còn thì bỏ qua.
- Giao diện dùng được `Save("tên")` và `Load("tên")` cho nút bấm, và các giá trị `saved.tên` (những gì đã `remember`), `engine.saves.tên` (1 nếu có bản lưu đó), `engine.saves.tên.level`, `engine.saves.tên.minutes` (đã chơi bao nhiêu phút), `engine.saves.tên.ago` (lưu cách đây mấy phút).
- Muốn người chơi chỉ lưu được ở những chỗ nhất định thì ghi `quick_save: false` trong `game_mode` của màn chơi, rồi gọi `save_game` ở đó.
- Khi chơi cùng nhau, chỉ chủ phòng lưu và mở được game, và khách bắt đầu lại ở cạnh chủ phòng. `remember` trong script của nhân vật người chơi thì máy của người đó nhớ, trong script khác thì máy chủ nhớ.

```rhai
// Đống lửa trại: tới gần thì lưu game, và nhớ đã nghỉ bao nhiêu lần.
let rests = 0;

fn construct() {
    this.add("BoxTrigger", "Around", #{ half_extent: vec3(150, 150, 100) });
    this.add("PointLight", "Glow", #{ intensity: 3000, color: color(1, 0.6, 0.3) });
}

fn begin_overlap(other) {
    if !other.is_player { return; }
    this.rests += 1;
    if this.rests > recall("most_rests", 0) { remember("most_rests", this.rests); }
    save_game("campfire");
}
```

## Vectơ và số

`vec3(x, y, z)`, `rotator(pitch, yaw, roll)` và `color(r, g, b)` tạo ra cùng một loại giá trị, đọc và ghi từng phần bằng `.x .y .z`, `.pitch .yaw .roll` hay `.r .g .b`. Cộng, trừ, nhân, chia được với nhau và với số.

| | |
|---|---|
| `.length()` `.normalized()` `.distance(b)` `.dot(b)` `.cross(b)` | |
| `rotation_of(hướng)` | Hướng xoay để nhìn về phía đó |
| `.forward` `.right` `.up` của một hướng xoay | Ba vectơ của nó |
| `lerp(a, b, t)` `clamp(x, thấp, cao)` `smoothstep(từ, đến, x)` | |
| `damp(giờ, đích, tốc độ, dt)` | Tiến dần tới đích, êm và không phụ thuộc số khung hình |
| `turn_towards(giờ, đích, nhiều nhất)` `wrap_degrees(góc)` | Cho góc, đi đường ngắn hơn |
| `sin` `cos` `tan` (radian) `sqrt` `exp` `floor` `ceiling` `round` | `floor(x)`, hay `x.floor()` |

`lerp`, `clamp`, `damp`, `smoothstep`, `turn_towards` và `wrap_degrees` nhận cả số lẫn vectơ.

```rhai
// Đèn lồng đung đưa, và quay về phía người chơi khi họ tới gần.
let swing = 12.0;

fn construct() {
    this.add("StaticMesh", "Mesh", #{ mesh: "Cube", scale: 0.4, emissive: 3, color: color(1, 0.6, 0.2) });
    this.add("PointLight", "Light", #{ intensity: 8, attenuation_radius: 700, color: color(1, 0.6, 0.2) });
}

fn tick(dt) {
    this.rotation.roll = this.swing * sin(time() * 2);
    let guest = player();
    if guest != () && this.distance(guest) < 600 {
        let wanted = rotation_of(guest.location - this.location);
        this.rotation.yaw = turn_towards(this.rotation.yaw, wanted.yaw, 90 * dt);
    }
    this.Light.intensity = damp(this.Light.intensity, 8 + random(-2, 2), 10, dt);
}
```

## Dùng chung mã

`import "scripts/shared.rhai";` ở đầu file lấy mọi hàm và hằng số của file kia. File chỉ có hàm thì không phải là một lớp, và không cần khai báo gì thêm.

## Chơi cùng nhau

Khi nhiều người chơi chung (`--host`, `--join`), game chạy ở máy chủ, các máy khác chỉ hiện lại những gì xảy ra ở đó. Script không phải lo gì: vị trí, thuộc tính, bộ phận, âm thanh, hiệu ứng và giao diện tự tới mọi máy. Chỉ có vài chỗ cần để ý:

| | |
|---|---|
| `players()` | Actor của mọi người chơi. `other.is_player` đúng với từng người |
| `other.player_name()` | Tên người đang điều khiển actor đó, `""` nếu không có ai |
| `other.ui_set("tên", giá trị)` `other.ui_get("tên")` `other.ui_show(file)` `other.ui_hide(file)` `other.ui_called("tên")` | Giống `ui_set`…, nhưng chỉ cho người đó. Không có `other.` thì là cho tất cả |
| `is_guest()` | Script đang chạy ở máy khách |

- `player_input` của mỗi người chỉ thấy nút bấm, hướng nhìn và giao diện của chính người đó. Hàm này chạy ở cả hai phía: máy của người chơi chạy ngay để khỏi phải chờ, máy chủ chạy lại để quyết định. Vì vậy những gì nhân vật cần nhớ phải nằm trong thuộc tính, không dựa vào thứ chỉ một máy biết.
- `const RUNS_AT_GUESTS = true;` ở đầu file nói rằng máy nào cũng tự chạy `begin_play`, `tick` và hẹn giờ của script này. Hợp cho những thứ chỉ phụ thuộc vào `time()`, như cánh quạt hay ngọn lửa: chuyển động mượt hơn và không tốn đường truyền. Thuộc tính thường vẫn đi từ máy chủ tới mọi máy, còn thuộc tính bắt đầu bằng `_` thì mỗi máy giữ riêng.

```rhai
// Cánh cối xay: máy nào cũng tự quay, và cùng một góc vì `time()` giống nhau.
const RUNS_AT_GUESTS = true;

// Độ mỗi giây.
let speed = 40.0;

fn construct() {
    this.add("Scene", "Axis");
    for side in 0..4 {
        let turn = rotator(0, 0, 90 * side);
        this.add("StaticMesh", "Sail" + side, #{
            parent: this.Axis, rotation: turn, location: turn.up * 150, scale: vec3(0.1, 0.6, 3), movable: true,
        });
    }
}

fn tick(dt) {
    this.Axis.rotation.roll = time() * this.speed;
}
```

## Màn chơi lớn

Nếu file màn chơi có `streaming: (reach: 15000)`, actor cách người chơi hơn 150 mét sẽ ngủ: thời gian của nó đứng yên, bộ phận của nó biến mất, nhưng nó nhớ mọi thuộc tính, vị trí và hẹn giờ. Lại gần thì nó thức dậy và đi tiếp.

- Gọi `send`, sửa bộ phận hay đẩy một actor đang ngủ sẽ đánh thức nó trong chốc lát.
- Đừng giữ `this.Mesh` của actor khác trong thuộc tính. Hãy giữ chính actor đó, rồi viết `door.Mesh` khi cần.
- Actor không có bộ phận nào, như một bộ đếm điểm, không bao giờ ngủ. Actor khác thì `this.wake_distance = 1.0 / 0.0;` trong `begin_play`, hoặc ghi `reach: inf` cho nó trong màn chơi.

## Khi có lỗi

Sai chính tả, biến không tồn tại, hàm lạ, thiếu tham số, file không có: tất cả được báo khi nạp màn chơi, trước khi script chạy, kèm dòng và gợi ý.

```text
scripts/door.rhai:12: there is no function `lenght`, did you mean `length`?
```

Lỗi khi đang chạy được in ra một lần, rồi game đi tiếp. Hàm chạy quá lâu (5 triệu bước) bị dừng, và script nghỉ tới khi file được lưu lại. Khi sửa file mà có lỗi, bản tốt gần nhất vẫn chạy.

`print(giá trị)` in ra terminal kèm tên file.

Khi lưu file trong lúc game chạy: hàm mới có hiệu lực ngay, thuộc tính chưa ai đụng tới nhận giá trị mới, còn lại giữ nguyên, và bộ phận được dựng lại.

## Script hay Rust?

Script chậm hơn Rust, nhưng đủ cho hầu hết mọi thứ trong game: một phép `this.x += 1` tốn khoảng nửa micro giây, nên một nghìn actor mỗi khung hình làm mười phép như vậy hết khoảng hai mili giây. Việc tính toán nặng, hay lớp có hàng nghìn bản, thì viết bằng Rust. Script và Rust gọi nhau được: `send` tới một lớp Rust sẽ vào `Actor::message`, còn `World::send` từ Rust gọi hàm của script.
