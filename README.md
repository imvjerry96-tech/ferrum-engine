# Ferrum

Ferrum là game engine viết bằng Rust, theo kiến trúc và cách gọi tên của Unreal Engine: World, Actor, Component,
Character Movement, trục Z hướng lên, đơn vị centimét. Mã được viết mới hoàn toàn từ tài liệu và bài báo công khai,
không dùng mã nguồn của Epic Games và không liên quan đến Epic Games.

Mọi thứ trong game đều là chữ: màn chơi, model, vật liệu, chuyển động, âm thanh, giao diện, script. Mọi thứ cũng chạy
được không cần cửa sổ và luôn cho cùng một kết quả. Nhờ vậy người và AI làm game trên cùng những file đó, và AI tự kiểm
tra được việc mình làm.

![Ngọn hải đăng quét sáng sân chơi dưới ánh trăng](docs/dem-trang.jpg)

Đi kèm là **Rivet**, một trò chơi góc nhìn thứ ba: robot thắp đèn đi nhặt sáu tàn lửa để thắp ngọn hải đăng và mở cổng.
Nhân vật, màn chơi, âm thanh và nhạc đều làm riêng cho dự án. [Xem một ván chơi](docs/rivet.mp4) do engine tự quay.

| | |
|---|---|
| ![Đuổi theo Wick, kẻ trộm tàn lửa](docs/san-choi.jpg) | ![Nhặt một tàn lửa trong góc tối](docs/hanh-lang.jpg) |
| ![Hải đăng vừa sáng, cổng đang mở](docs/hai-dang.jpg) | ![Sân chơi và con đường qua thung lũng](docs/thung-lung.jpg) |

## Chơi thử

Cần Rust 1.95 trở lên và card đồ họa hỗ trợ Vulkan. Trên Linux cần thêm gói phát triển của ALSA và libudev.

```bash
cargo run --release -p rivet
```

| Phím | Tác dụng |
|---|---|
| W A S D, chuột | Đi, nhìn quanh. Tay cầm cũng dùng được |
| Space, Shift trái | Nhảy, chạy nhanh |
| Esc | Menu: chơi cùng nhau, lưu game, cài đặt, tiếng Việt hoặc tiếng Anh |
| F6, F7 | Lưu game, về chỗ đã lưu |
| F11, F12 | Toàn màn hình, chụp ảnh |
| F1, F3, F5 | Xem từng buffer của renderer, đo tốc độ, nạp lại màn chơi |

Để người khác vào chơi cùng, chọn "Chơi cùng nhau" trong menu, hoặc chạy với `--host` ở một máy và `--join ĐỊA_CHỈ` ở
các máy kia.

## Làm game

### Trình biên tập

```bash
cargo run --release -p rivet -- --edit
```

### Scaffold game mới

Một lệnh dựng game mới trong `games/`: crate kế thừa version workspace,
boilerplate `Game` compile được, level có sáng với trời:

```bash
cargo run -p ferrum_launch --bin scaffold -- mygame
cargo run -p mygame -- --check
```

![Trình biên tập đang mở màn chơi của Rivet](docs/trinh-bien-tap.jpg)

Kéo thả vật vào màn chơi, dời, xoay, phóng to, sửa mọi thuộc tính, hoàn tác, chơi thử ngay bên trong bằng F5. Trình biên
tập chỉ sửa đúng những dòng cần sửa trong file, nên ghi chú và cách trình bày của bạn vẫn còn nguyên.

### Sửa bằng chữ

Cứ để game chạy, sửa file rồi lưu, thay đổi hiện ra ngay. Mọi nội dung của Rivet nằm trong
[games/rivet/content](games/rivet/content):

| Thư mục | Là gì |
|---|---|
| [levels](games/rivet/content/levels), [prefabs](games/rivet/content/prefabs) | Màn chơi và những cụm vật dùng lại được |
| [models](games/rivet/content/models) | Model tả bằng chữ, có xương và chuyển động. File glTF cũng dùng được |
| [materials](games/rivet/content/materials), [textures](games/rivet/content/textures) | Vật liệu, và texture tính từ công thức hoặc từ ảnh |
| [motions](games/rivet/content/motions) | Khi nào nhân vật đứng, đi, chạy, nhảy |
| [effects](games/rivet/content/effects) | Lửa, khói, bụi, pháo hoa |
| [sounds](games/rivet/content/sounds), [music](games/rivet/content/music) | Âm thanh từ công thức, nhạc từ nốt. File WAV, OGG, MP3, FLAC cũng dùng được |
| [terrain](games/rivet/content/terrain) | Địa hình từ công thức hoặc ảnh, kèm cỏ và cây |
| [ui](games/rivet/content/ui), [texts](games/rivet/content/texts) | Giao diện và chữ của từng ngôn ngữ |
| [scripts](games/rivet/content/scripts) | Luật chơi viết bằng script |

Khi file có lỗi, game giữ bản cũ và nói rõ sai ở đâu, có thể dùng gì:

```text
levels/courtyard.ron: line 87: `Lift`: no class `Elevator`; known: Beacon, DirectionalLight, Ember, Gate, Lift, ...
```

### Script

Mỗi file `.rhai` là một loại actor. Ví dụ, một người canh cổng tự tìm đường đi theo người chơi:

```rust,ignore
fn construct() {
    this.add("Capsule", "Capsule");
    this.add("CharacterMovement", "Movement", #{ orient_rotation_to_movement: true });
    this.add("SkeletalMesh", "Body", #{ mesh: "models/robot_red.ron", motion: "motions/robot.ron" });
}

fn begin_play() {
    this.follow(player(), 300);
}
```

[Hướng dẫn viết script](docs/scripts.md) kể hết các hàm, sự kiện, cách lưu game, chơi mạng, tìm đường và khớp nối. Hai
robot trong sân là ví dụ dài hơn: [wick.rhai](games/rivet/content/scripts/wick.rhai) trộm một tàn lửa rồi bỏ chạy,
[sweeper.rhai](games/rivet/content/scripts/sweeper.rhai) quét sân cả ngày.

### Actor bằng Rust

Dùng Rust khi cần nhanh hơn hoặc cần thư viện khác. `#[derive(Object)]` đóng vai trò của `UCLASS`, `#[property]` đóng
vai trò của `UPROPERTY`: những trường này sửa được từ màn chơi và trong trình biên tập.

```rust
use ferrum_engine::{Actor, ActorId, Ctx, Object, Vec3};
use ferrum_engine::components::{BoxTrigger, CharacterMovement};

/// Ném nhân vật lên cao khi bước vào.
#[derive(Object)]
struct JumpPad {
    #[property(category = "JumpPad", min = 0.0)]
    power: f32,
    /// Các máy khác cũng biết, và game đã lưu còn nhớ.
    #[state]
    times_used: u32,
}

impl Default for JumpPad {
    fn default() -> Self {
        Self { power: 1200.0, times_used: 0 }
    }
}

impl Actor for JumpPad {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Trigger", BoxTrigger { half_extent: Vec3::splat(60.0) });
    }

    fn begin_overlap(&mut self, ctx: &mut Ctx, other: ActorId) {
        let movement = ctx.world.find_component::<CharacterMovement>(other);
        if let Some(movement) = movement.and_then(|id| ctx.world.component_mut(id)) {
            movement.launch(Vec3::Z * self.power);
            self.times_used += 1;
        }
    }
}
```

Đăng ký class trong hàm `register` của [main.rs](games/rivet/src/main.rs) bằng `classes.register::<JumpPad>();`, rồi đặt
vào màn chơi:

```text
(class: "JumpPad", location: (-1400, 200, 50), properties: {"power": 1500.0}),
```

## Dùng từ dòng lệnh hoặc từ AI

Không cần cửa sổ, bước thời gian cố định, cùng đầu vào thì cùng kết quả. Chụp ảnh sau khi đi thẳng một giây rưỡi:

```bash
cargo run --release -p rivet -- --headless --frames 120 --input "0.5 +W" --screenshot shot.png
```

Xem màn chơi bằng chữ, nhìn từ trên xuống: đi được chỗ nào, cao thấp ra sao, ai đang ở đâu:

```bash
cargo run --release -p rivet -- --map "-2500,-2200,2900,2200"
```

Tìm lỗi trong mọi file của game, trong khoảng ba giây:

```bash
cargo run --release -p rivet -- --check
```

Soi một file model: chiều cao, tâm khối, slot vật liệu, xương, clip, và lỗi lưới — tam giác suy biến, mặt lộn chiều, cạnh hở, đỉnh trùng — in ra chữ hoặc JSON để AI đọc số rồi sửa model:

Soi surface của chính game — class nào, part nào, property nào đọc được hay
ghi được, script gọi được những hàm gì — không cần đọc source:

```bash
cargo run -p rivet -- --describe classes --describe-md > SURFACE.md
cargo run -p rivet -- --describe functions --describe-md
cargo run -p rivet -- --describe Health
```

```bash
cargo run --release -p ferrum_launch --bin inspect_model -- games/rivet/content/models/robot.ron
cargo run --release -p ferrum_launch --bin inspect_model -- models/t.ron --json --strict
```

`--strict` thoát với mã 1 khi lưới có lỗi, tiện cho script kiểm tra tự động. Cạnh hở và đỉnh trùng chỉ báo cáo, không tính là lỗi: sheet vốn hở, còn đỉnh trùng thường là nhiễu đường may của hình do engine sinh ra.

Chụp ảnh model từ sáu góc rồi ghép thành một tấm, để proportions, khe hở và texture kéo giãn thấy ngay trong một ảnh:

```bash
cargo run --release -p ferrum_launch --bin turntable -- games/rivet/content/models/robot.ron
cargo run --release -p ferrum_launch --bin turntable -- models/robot.ron --clip Walk --out walk.png

`--anim-sheet` biến filmstrip thành sheet cho người làm hoạt hình: mỗi frame hai góc camera, nhãn `f{k} {t:.2}s` dưới từng tile, và panel cuối vẽ motion arc — quỹ đạo root nhìn từ trên; clip đi tại chỗ thì panel tự đổi sang đường cao độ của joint dao động mạnh nhất:

```bash
cargo run --release -p ferrum_launch --bin turntable -- models/robot.ron --clip Walk --anim-sheet --out sheet.png
```

Sáu góc: front, back, left, right, three-quarter, và một tile normal-shading để soi shading. `--clip` chuyển sang dải ảnh theo thời gian của clip (mặc định 8 frame, `--frames` để đổi). `--size W,H` đổi kích thước từng tile, `--json` in metadata. Cần một GPU headless; thoát mã 2 nếu không load được.

Soi các clip của một model với xương của nó: mọi joint tên thật có, thời gian mỗi track đi lên, mọi key và event nằm trong clip, và joint nào không clip nào động tới — không cần card đồ hoạ:

```bash
cargo run --release -p ferrum_launch --bin check_anim -- games/rivet/content/models/robot.ron
cargo run --release -p ferrum_launch --bin check_anim -- models/robot.ron --json --strict
```

`--strict` thoát mã 1 khi có problem (joint lạ, thời gian không đi lên, duration âm); warning (key đơn lẻ, key hay event nằm ngoài khoảng clip) chỉ báo cáo. `--lock JOINT` thì đo slide một lần nữa trên pose đã pin: mỗi run chân chạm sàn được ghim về điểm đặt chân xuống (ramp 2 frame ở biên run, run chạy tới hết clip thì không ramp ra), warning in số cm slide còn lại so với trước khi lock — chân trượt 19.9 cm thành 0.0 cm trong fixture skater.

Trên tầng cấu trúc, nó còn sample clip đã dựng ở 30 picture/giây và nhìn vào chuyển động thật: bàn chân xuyên xuống sàn (z dưới −0.5 cm), bàn chân trượt trên sàn lúc đang plant (run ≥ 3 frame, lệch > 2 cm — chân swing đang trên không được miễn), và cú xoay giật vượt 4 lần nhịp tự động của clip (pop). Penetration với trượt chân tính là problem, pop là warning, cả ba kèm số frame. Robot rivet và 26 model trong content đều qua sạch: 0 problem.

Sửa clip của một model mà không đụng hình học — `anim_edit` chỉ viết lại khối `clips: { … }`, parts, joints và materials giữ nguyên từng byte:

```bash
cargo run --release -p ferrum_launch --bin anim_edit -- models/robot.ron --clip Walk \
  --set hips turn 0.45 0 0 20 --event 0.3 footstep --duration 1.0
cargo run --release -p ferrum_launch --bin anim_edit -- models/robot.ron --clip Walk --show
```

`--set` thêm hoặc thay một key (track luôn giữ thứ tự thời gian), `--remove JOINT` xoá track của joint, còn `--loop`, `--mirror`, `--rename` và `--out PATH` để ghi ra chỗ khác. File được parse lại ngay sau khi ghi và phải còn đủ clip. Một lưu ý: comment nằm trong khối `clips:` sẽ mất khi ghi lại — mọi thứ khác nguyên vẹn.

Chuyển một clip từ model này sang model khác — `retarget` đọc clip ra từ model nguồn, tìm khớp tương ứng trên model đích (theo tên, theo quy ước đặt tên — `mixamorig:LeftArm` và `left_arm` là cùng một xương — hoặc tay qua `--map`), viết lại từng key turn sao cho xương đích chỉ về cùng hướng xương nguồn, rồi ghép clip vào khối `clips: { … }` của file đích; hình học không đụng tới:

```bash
cargo run --release -p ferrum_launch --bin retarget -- rig_nguon.ron rig_dich.ron Walk --map mixamorig:LeftArm=left_arm
cargo run --release -p ferrum_launch --bin retarget -- robot.ron sweeper.ron Idle --show
```

Hai rig dùng chung một quy ước thì key nguyên xi chuyển thẳng; rig mà xương rest quay khác chiều thì mỗi key được chỉnh qua phép căn chỉnh rest để world rotation vẫn khớp. Shift và scale chuyển nguyên giá trị (là offset, không phải hướng). Clip được build thử trên skeleton đích trước khi ghi, file được parse lại sau khi ghi — joint lạ hay thời gian không đi lên là lỗi ngay tại chỗ, không cần card đồ hoạ.

Đưa scene Blender vào engine không cần mở Blender — `blender_bridge` chạy Blender background mode với `tools/blender_bridge.py`: scene của một `.blend` (hoặc fixture tự dựng khi không có file: armature hai xương, cube skinned, keyframe rotation) được export thành `.glb` kèm animation, rồi chính importer glTF của engine đọc lại để chứng minh dùng được thật — parts, skeleton và clips:

```bash
cargo run --release -p ferrum_launch --bin blender_bridge -- scene.blend --out scene.glb
cargo run --release -p ferrum_launch --bin blender_bridge -- --out fixture.glb
```

Một bẫy đã đo: Blender adopt thư viện chuẩn của python binary nó tìm thấy trên PATH — bản nào khác layout (Hermes tool pythons, Homebrew, conda) là nó chết trên `import pickle` hay `import math` trước cả khi chạy tới script. Bridge lọc mọi PATH entry chứa file `python*` khỏi PATH của child và resolve blender bằng absolute path trước khi spawn; không còn python binary nào thì Blender chỉ mất multiprocessing, export vẫn chạy.

`.glb` từ TRELLIS / Hunyuan3D / TripoSR đi qua một lệnh rồi thành model của engine: `auto_rig` đọc file, đặt mesh lên ground ở gốc toạ độ, scale theo `--height` (cm), mỏng mesh xuống `--decimate` tam giác, dựng skeleton stand-in (`--rig human | quad`) cho mesh chưa có xương rồi gán skin theo 4 joint gần nhất, và ghi lại thành `.glb` qua `gltf_export` — skeleton và clip có sẵn trong file đi qua nguyên vẹn:

```bash
cargo run --release -p ferrum_launch --bin auto_rig -- trellis_out.glb --height 180 --decimate 40000 --rig human
```

Shape key (morph target) đi qua file glb nguyên vẹn: import đọc `targets` + `weights` của primitive, export ghi lại đúng định dạng đó — một chiều facial animation từ Blender chạy vào engine không cần công cụ trung gian. `Mesh::morphed(&weights)` trộn morph trước skinning đúng thứ tự glTF quy định; mesh đã simplify (mất đỉnh) thì shape key bị bỏ thay vì lệch vị trí.Weights nằm ở cấp mesh khi ghi file vì gltf-rs đọc từ đó, còn primitive cũng mang theo cho reader chuẩn spec. Weight morphs chạy được theo thời gian: glTF morph-weight channel thành `MorphTrack` trong clip, RON viết `morph: {"smile": [(0, 0), (1, 1)]}`, `SkeletalMesh` tựblend khi weights đổi, và `pose_desk --morph NAME=WEIGHT` bend shape key vào pose bake.

Shape key viết thẳng trong `models/*.ron` cũng được: mỗi part nhận `morphs: {"tên": [(dx, dy, dz), ...]}` — một delta mỗi đỉnh của shape, theo thứ tự build; sai số lượng thì error báo cả hai con số (số đỉnh đọc được từ `inspect_model`). Delta đi kèm copies và mirror (mirror tự lật y), và bị bỏ khi modifier làm đổi số đỉnh — cùng quy tắc với mesh đã simplify. Bản morph là một snapshot nên mang `AssetId` riêng — cache GPU keyed by id sẽ trả vertices cũ nếu hai bản dùng chung id.

Ghép hình học không cần viết đỉnh: mỗi part trong `models/*.ron` nhận `modifiers` áp theo thứ tự trước khi đặt part — `Subdivide(levels)`, `Taper(toward)`, `Bend(angle)`, `Twist(angle)`, `Noise(cm, seed)`, `Carve(op, shape)`; trục Z hướng lên nên taper/bend/twist đo theo chiều cao:

```ron
(shape: Cylinder(radius: 8, height: 40), material: "paint",
 modifiers: [Taper(toward: 0.4), Twist(angle: 30), Noise(cm: 1.5, seed: 7)])
```

Đối xứng hai bên đã có sẵn: `mirror: true` nhân bản part qua trục y và đổi tên joint left↔right.

Boolean CSG chạy ngay trong modifier stack: `Carve(op: Subtract | Union | Intersect, shape: ...)` với shape bất kỳ trong `shapes.rs` làm cutter (cutter lồi hoặc lưới lồi đều được). Mỗi tam giác của part bị cắt thành các cell lồi nguyên khối nằm trọn trong hoặc trọn ngoài cutter rồi mới vá lại, nên volume exact và tường/cap khớp nhau cạnh-với-cạnh:

```ron
(shape: Box(size: (6, 6, 6)), modifiers: [
  Carve(op: Subtract, shape: Ball(size: (4, 4, 4))),
  Taper(toward: 0.4),
])
```

Ngay sau mỗi lần cut, `gate()` chạy trước khi modifier nào khác chạm vào mesh: hàn các điểm trùng (0.001 cm), bỏ tam giác sliver ≤ 1e-6 cm², tam giác trùng và điểm chết — để `Subdivide` hay auto-skin sau này không nuốt phải mesh hỏng. Skin của part đi theo: weight nội suy tại điểm cut mới, và tường cap của cutter mượn skin của điểm gần nhất.

Pose layers chồng clip lên clip: `layers` của model là danh sách clip cộng dồn, mỗi layer có weight riêng và mask joint riêng (`joints: ["left_arm"]`, rỗng = mọi joint). Mỗi layer là một NLA strip: thêm `start`/`end` (giây tính vào base clip) để strip chỉ chạy trong cửa sổ đó — `start: 0.5, end: 2.0` plays the layer from half a second to two seconds, `end: 0` runs to the end. Strip ngoài cửa sổ không fold gì, nên nhiều strip chồng nhau trên cùng một joint là chuyện bình thường. Mỗi layer chọn cách gặp pose bên dưới qua `mode`: `"additive"` (mặc định — rotation của layer nhân vào base, translation cộng vào, scale theo weight), `"mixed"` (pose layer sample được blend vào base theo weight), `"replace"` (joint trong mask nhận nguyên pose layer — weight chỉ gate strip bật/tắt, không blend). `Model::posed(base, time, &[("Wave", 1.0)])` fold từng layer lên base clip: rotation của layer nhân vào base, translation cộng vào, cả hai scale theo weight layer × weight pose — weight 0 trả về đúng base pose. Layer gọi tên joint skeleton không có thì fail lúc load kèm tên joint đó, cùng luật clip tracks đang dùng:

```ron
layers: [(name: "Wave", weight: 0.5, joints: ["left_arm"],
          clip: (duration: 1,
                 turn: {"left_arm": [(0, (0, 0, 90))]},
                 shift: {"left_arm": [(0, (0, 8, 0))]}))]
```

Chi dài hơn ba joint thì dùng `Skeleton`'s FABRIK: `fabrik(skeleton, pose, chain, target, iterations)` giải không gian world cho chain bất kỳ độ dài — pass lùi trải chain từ target, pass trước trải từ root, giữ nguyên độ dài xương — rồi ghi về local translation; `pin_chain` giải trên bản copy rồi cho chain đi một phần đường tới nghiệm theo weight. Chain không phải parent chain thì từ chối, không chạm pose.

## Fixture .glb thật

`tests/fixtures/antique_camera_multi.glb` (800 KB) là bản CC0 của Antique
Camera (Khronos glTF Sample Assets) đã strip texture nhưng giữ nguyên
geometry: 2 materials trên một mesh, seam vertices tách sẵn, node mang mesh
scale non-uniform `[0.57, 1.14, 0.285]` và nguồn Y-up. Test
`the_committed_fixture_glb_drives_the_whole_pipeline` chạy cả pipeline
`auto_rig --height 100 --decimate 4000 --rig human` trên nó: materials sống
sóng, UV còn, seam tách, Y-up thành Z-up đúng span × scale, height ra đúng
100 cm sau normalize lần hai (decimate ăn corner vertex), rig sống,
triangles ≤ budget.

## Pose library

Trang Keys của editor nối trọn vòng: nút **Save pose** ghi pose tại playhead vào
`content/poses/`, nút **Load pose** đưa pose về thành keys trên working clip tại
playhead — cùng một thư mục library mà `pose_desk --save/--load` dùng, nên pose
compose bằng CLI nạp vào GUI chỉnh và ngược lại.

`pose_desk --save NAME` ghi pose đang compose vào `games/rivet/content/poses/NAME.ron`
(một transform mỗi joint, RON); `--load NAME` đặt pose đó làm base rồi locks/squash đè lên. File pose là asset thường: `Kind::Pose` nhận diện bằng key `joints` không kèm
`parts`, `check.rs` check từng file, editor hiện icon motion và không kéo-thả thành
actor. Pose lưu đã carrying squash + plant, nên reload thì bỏ `--lock`/`--squash` —
locks re-anchor theo clip, giữ lại sẽ kéo foot về anchor của frame khác.

## Lock, squash & reach trong render path

`SkeletalMesh` component nhận hai property mới: `lock` (tên joint — chain
parent-to-joint của nó bị pin vào chỗ joint đứng khi lock catch, anchor bắt
một lần và invalidate theo trạng thái clip) và `squash` (0–1, cartoon pull
trên delta pose giữa hai tick qua `squash::apply_delta`, giữ volume
`1/sqrt(s)`). Cùng đường evaluation đó, `reach` (tên joint) + `reach_target`
(điểm đến, trong không gian model) + `reach_weight` (0–1) solve chain FABRIK
về một điểm bất kỳ — tay với đồ, chân bước lên bậc; script gọi `reach_to()`
mỗi frame để aim vào thứ đang động. Cả ba mặc định off: đường off không gọi
solver nào, không tốn perf màn không dùng. Pose cuối (lock + squash + reach)
nằm ở `posed()` và đi vào skinning + socket children. Test engine: foot đứng
yên ≤0.5 cm qua 20 tick có lock; squash 0.6 chạm scale; reach 1.0 kéo hand về
target trên đầu; lock joint không tồn tại thì nothing.

## Sculpt Mesh (editor)

Trang **Sculpt Mesh** đẩy vertex bằng brush: toggle **Drag sculpt** bắt
viewport raycast con trỏ vào mesh (`work.touch` → điểm chạm) và xếp trung
tâm stroke vào hàng đợi; panel drain hàng đợi mỗi frame và gọi
`sculpt::stroke` từng điểm — vertex đi theo normal riêng của nó với falloff
`1 - (d/r)^2`, mượt như terrain sculpt. Mỗi stroke repack normal của các vertex
nó chạm tới, nên bulge sáng đúng hình mới — và stroke kế tiếp đẩy theo đúng
hướng. `sculpt::pick` (Möller–Trumbore,
triangle gần nhất) là đường raycast riêng khi không cần scene touch. Reset
trả đúng file, `Export .glb` bake mesh đã sculpt (bounds tính lại, topology
giữ nguyên). Working vertices nằm trong panel cho tới khi export.

**Live feedback:** mỗi nhát stroke (drag lẫn Push) gọi
`Assets::model_sculpted` — `Mesh::with_vertices` giữ nguyên topology, tính lại
bounds, rồi `Cache::replace` đặt model mới vào cache và bump `Assets::changes`
để extract của viewport bỏ bake cũ và vẽ lại ngay. Viewport thấy mesh biến
dạng tức thì như terrain paint.

`sculpt::stroke` ở `ferrum_asset` có bốn test: centre đẩy đầy đủ, rim không
nhúc nhích, mỗi vertex đi theo normal của nó, và `pick` ray meet sheet. Ba
test panel: push move + reset restores, export magic `glTF`, và drag queue
drain move + reset. Trang Sculpt cũ vẫn là terrain sculpt riêng.

## Keys (editor)

Trang **Keys** trong editor là bàn keyframe: chọn model, chọn clip, pose một
joint bằng sáu slider (dịch + xoay degree), `Grab` đọc giá trị track tại
playhead vào slider, `Key` ghi slider vào track đúng giờ playhead (thay key
cùng giờ, giữ thứ tự), list key có nút drop từng key, `Export .glb` bake
working clip thành .glb. Working clip nằm trong panel cho tới khi bấm export
nên không gì trên đĩa động cho tới lúc đó. Test headless bấm tab Keys rồi Load
qua harness `Person`; ba test unit đo keying, delete và export magic `glTF`.

## Pose desk

`pose_desk` ghép pose rồi bake thành `.glb` tĩnh: `pose_desk MODEL --clip Walk
--time 0.2 --layer Wave=0.5 --lock left_foot --squash 0.5 --plant-z 9 --out
posed.glb`. Lock tìm plant run của joint trên chính clip đó (ngưỡng tiếp sàn
đổi bằng `--plant-z`, mặc định 1 cm), pin chain parent-to-joint về anchor và
báo cáo khoảng trượt trước/sau trong JSON; pose sau đó đi qua squash rồi thành
một clip một frame — mỗi joint một key — nên file .glb mang pose như animation
của riêng nó, viewer glTF nào cũng thấy figure đứng trong đó. Verify thật trên
robot: left_foot trượt 20.3 cm trước pin, 0.00002 cm sau pin, 16 joint đổi
tư thế, 58,518 tam giác, file 6.7 MB đúng magic `glTF`.

Squash & stretch là lớp cartoon trên pose đã fold layer: `Model::posed_squashed(base, time, layers, squash)` giãn joint chuyển động nhanh dọc trục xương của nó (tối đa +30% ở `squash = 1`), dẹt joint đang rơi mà chạm sàn, hai trục còn lại co `1/sqrt(s)` nên volume từng joint không đổi — test đo product ba scale axis trước sau, lệch < 1e-4. Trục xương lấy từ chỗ joint con nằm trong rest pose, không cần cấu hình.

| Tùy chọn | Để làm gì |
|---|---|
| `--input` | Bấm phím, bấm nút, gõ chữ, chụp ảnh giữa chừng |
| `--dump-state` | In vị trí mọi actor, tiếng đang nghe được và chữ đang hiện |
| `--movie`, `--sound`, `--hear` | Quay video, thu tiếng, tả một âm thanh bằng số |
| `--describe` | Kể các class, thuộc tính và hàm của script |
| `--save`, `--load` | Lưu game khi kết thúc, chơi tiếp từ đó |
| `--players`, `--lag`, `--jitter`, `--loss` | Nhiều người chơi trên một máy, với mạng xấu tùy ý |
| `--bench` | Đo thời gian của từng phần trong khung hình |
| `--camera`, `--view`, `--size`, `--language`, `--no-interface` | Nhìn từ đâu, xem gì, bằng tiếng gì |
| `--resolution`, `--no-rays` | Dựng bao nhiêu phần điểm ảnh, có dò tia hay không |

Danh sách đầy đủ ở `--help`.

## Phát hành

```bash
cargo build --profile shipping -p rivet --no-default-features
```

```bash
./target/shipping/rivet --pack rivet-game
```

Kết quả là một file duy nhất, chứa cả chương trình lẫn nội dung, chép sang máy Linux khác là chơi được. Rivet nặng
138 MB, hoặc 26 MB với `--small`.

## Bên trong

| Unreal | Ferrum | Có gì |
|---|---|---|
| Core, CoreUObject | [ferrum_core](crates/ferrum_core/src), [ferrum_object](crates/ferrum_object/src), [ferrum_macros](crates/ferrum_macros/src) | Toán, tên, reflection; handle an toàn thay cho garbage collector |
| Engine | [ferrum_engine](crates/ferrum_engine/src) | World, Actor, Component, Character Movement, animation, hạt, nạp màn chơi theo vùng, lưu game, chơi mạng có đoán trước và sửa sai |
| Asset pipeline | [ferrum_asset](crates/ferrum_asset/src) | glTF, model và texture bằng chữ, nén texture (BC4, BC5, BC7), địa hình, đóng gói, nạp lại khi file đổi |
| Renderer, Nanite, Lumen | [ferrum_render](crates/ferrum_render/src) | Hình học chia cụm vẽ thẳng từ card đồ họa, ánh sáng dội và phản chiếu bằng ray tracing, bầu trời vật lý, sương mù có tia nắng, sao, bóng mềm, bloom, khử răng cưa và phóng to ảnh theo thời gian |
| Chaos | [ferrum_physics](crates/ferrum_physics/src) | Vật rắn, trace, sweep, bản lề, dây, lò xo, chạy trên nhiều luồng |
| Navigation | [ferrum_navigation](crates/ferrum_navigation/src) | Tìm đường, tránh nhau trong đám đông, tự cập nhật khi vật bị dời |
| Audio | [ferrum_audio](crates/ferrum_audio/src) | Âm thanh 3D theo vị trí tai, vang, bị che, nhạc nhiều lớp |
| UMG, Slate | [ferrum_ui](crates/ferrum_ui/src) | Giao diện bằng chữ, hiệu ứng, nhiều ngôn ngữ, dùng bằng chuột, phím hoặc tay cầm |
| Blueprint | [ferrum_script](crates/ferrum_script/src) | Script, sửa là chạy ngay |
| Networking | [ferrum_net](crates/ferrum_net/src) | UDP, gửi lại phần bị mất, giả lập mạng xấu |
| Editor | [ferrum_editor](crates/ferrum_editor/src) | Màn chơi, thuộc tính, kho nội dung, chơi thử, có tiếng Việt |
| Launch, UnrealPak | [ferrum_launch](crates/ferrum_launch/src) | Cửa sổ, tay cầm, chạy không cửa sổ, quay video, đo tốc độ, đóng gói |

Khoảng 68.000 dòng Rust và 4.300 dòng shader. Một số việc nền tảng do thư viện khác lo: wgpu (gọi Vulkan), rapier (giải
va chạm), rhai (chạy script), egui (nút và ô chữ của trình biên tập), cosmic-text và zeno (vẽ chữ), cpal (đưa tiếng ra
loa), symphonia (đọc file nhạc, giấy phép MPL-2.0), gilrs (tay cầm), winit, meshopt, miniz_oxide. Phông chữ Noto Serif
Display, Adwaita Sans và Adwaita Mono theo giấy phép SIL Open Font License.

![Bốn người cùng chơi](docs/choi-cung.jpg)

## Nhanh tới đâu

Thời gian card đồ họa cần cho một khung hình của Rivet, đo trên RTX 5070 Ti:

| Kích thước ảnh | Có dò tia | Không dò tia |
|---|---|---|
| 1920x1080 | 7,8 ms, 128 hình/giây | 3,5 ms, 288 hình/giây |
| 2560x1440 | 12,7 ms, 79 hình/giây | 5,1 ms, 195 hình/giây |
| 3840x2160 | 13,7 ms, 73 hình/giây | 6,1 ms, 165 hình/giây |
| 3840x2160, dựng đủ mọi điểm ảnh | 26,0 ms, 38 hình/giây | 9,4 ms, 106 hình/giây |

Ở 4K, cửa sổ game chỉ dựng 2560x1440 điểm ảnh và lấy phần còn thiếu từ những khung hình trước, giống như TSR của
Unreal. Đổi trong menu cài đặt hoặc bằng `--resolution`.

Bộ xử lý (Ryzen 9 9900X) cần khoảng 2,2 ms cho mỗi khung hình ở 1920x1080. Những màn thử nặng hơn, cũng ở 1920x1080:

| Màn thử | Mỗi khung hình |
|---|---|
| 1,7 tỉ tam giác trong tầm mắt | 5,8 ms card đồ họa, 173 hình/giây |
| 100.000 vật đứng yên | 1,8 ms bộ xử lý, 6,1 ms card đồ họa |
| 2.000 thùng gỗ đang rơi | 3,5 ms bộ xử lý, 4,4 ms card đồ họa |
| 1.000 robot tự đi giữa 250 khối nhà | khoảng 10 ms bộ xử lý, 4,7 ms card đồ họa |

## Kiểm tra

```bash
cargo test --workspace
```

Hơn 460 bài kiểm tra, trong đó một robot chơi Rivet từ đầu đến cuối chỉ bằng phím và chuột, rồi chơi lại qua một mạng
chậm và hay mất gói ([playthrough.rs](games/rivet/src/playthrough.rs)). Phần vẽ được kiểm tra trên card đồ họa thật.

Mỗi push lên GitHub chạy [ci.yml](.github/workflows/ci.yml): build toàn
workspace rồi test serial bộ crate không cần GPU — 218 bài trên runner, còn
phần vẽ tự chứng minh bằng cách compile; runner không có GPU nên không giả render.

## Cinematic

Một cảnh là một file JSON: thời lượng, track camera (mỗi key là một lúc), track nhân vật, event và sound. Event làm vừa một motion và có thể kèm một sound; `repeat` thì chạy lại từ đầu; `--cinematic-start` mở cảnh giữa chừng.

```text
{
  "duration": 4.0,
  "cameras": [
    { "target": "Cam", "at": 0.0, "duration": 2.0, "keys": [
      { "at": 0.0, "location": [0.0, 0.0, 800.0] },
      { "at": 2.0, "location": [0.0, 0.0, 800.0] } ]},
    { "target": "Cam", "at": 2.0, "duration": 2.0, "keys": [
      { "at": 2.0, "location": [0.0, 0.0, 1800.0] },
      { "at": 4.0, "location": [0.0, 0.0, 1800.0] } ]}
  ],
  "actors": [
    { "target": "PoolFloor", "keys": [
      { "at": 0.0, "location": [200.0, 0.0, -90.0] },
      { "at": 4.0, "location": [200.0, 0.0, -390.0] } ]}
  ],
  "events": [
    { "at": 1.0, "target": "Player", "clip": "models/robot.ron#Cheer",
      "sound": "sounds/fire.txt" }
  ],
  "sounds": [
    { "at": 2.5, "sound": "sounds/fire.txt", "location": [0.0, 0.0, 100.0] }
  ]
}
```

Tên sound là đường dẫn trong content, ví dụ `sounds/fire.txt`, không phải tên trần. Mẫu chạy được là `games/rivet/content/cinematics/demo.json`:

```bash
cargo run -p rivet -- --headless --frames 240 \
  --level levels/courtyard.ron \
  --cinematic games/rivet/content/cinematics/demo.json \
  --movie out.mp4
```

Thêm `--screenshot out.png` để lấy một khung, `--cinematic-start 1.5` để mở từ 1,5 giây, `--frames` để đổi số khung. Ghép cả hai: `--cinematic-start 0.5 --screenshot a.png` là khung đúng ở 0,5 giây, nên đổi mốc là đổi được khung bất kỳ trong cảnh.

Sửa cinematic bằng terminal, không cần cửa sổ:

```bash
cargo run -p ferrum_launch --bin cinematic_edit -- games/rivet/content/cinematics/demo.json
```

Lệnh: `list` xem timeline, `event 2.5 Player models/robot.ron#Walk sounds/fire.txt` thêm một motion (tuỳ sound), `sound 3.2 sounds/fire.txt Player [0,0,100]` thêm sound (gần actor hoặc tại một điểm), `del e 2` / `del s 1` xoá theo số trong `list`. Mỗi lệnh ghi lại file ngay, nên không mất công sửa.

Muốn di chuyển một actor hay đổi camera, dùng track thay cho số thứ tự: `keys actors 1` in ra key của actor 1, `setkey actors 1 2 2.0 [0,0,-250]` đổi key 2 thành 2,0 giây tại chỗ đó, `addkey actors 1 3 3.0 [500,0,-400]` thêm key ở vị trí 3 và sắp lại theo thời gian, `delkey cameras 2 2` xoá key 2 của cắt thứ 2. `camera` là track camera, `cameras N` là cắt thứ N, `actors N` là actor thứ N.

Thêm hoặc xoá cả track: `addtrack actors PoolFloor 1.0 [300,0,-200]` tạo track actor với một key, `addtrack cameras Cam 2.0 [0,0,1800]` tạo cắt camera, `deltrack actors 2` xoá actor thứ 2. Muốn đổi event thành motion khác mà không xoá: `setevent 2 Player models/robot.ron#Run`, thêm sound sau motion là `setevent 2 Player models/robot.ron#Run sounds/fire.txt`, bỏ sound thì ghi hết ba thứ. Muốn đổi actor mà một sound đang gắn: `setsound 1 Player`. Muốn đổi actor hay camera mà một track điều khiển: `settrack actors 2 Helper2`, `settrack cameras 3 Cam2`.

## So với Unreal

- **Đồ họa:** hình học đến từng phần: mesh thiếu được xếp hàng và pump vài cái mỗi khung hình
  (placeholder Cube đến khi về). Nước động đã có: sheet sóng dựng lại mười lần mỗi giây trên hồ.
  Da đã có: material mang `wrap`, light vòng qua mép terminator thay vì cắt
  phẳng — mặt robot trong courtyard dùng thử. Tóc đã có: card treo theo joint đầu của robot, dựng lại mười lần mỗi giây (`HairCap`); banner vải cũng đã vẽ đúng sheet vải nó dệt. Bóng đổ có cache theo page rồi: mỗi page (một phần tư cascade) nhớ nó nhìn
thấy gì, camera dịch trong một page thì giữ nguyên, qua page mới vẽ lại —
invalidation theo page của virtual shadow maps. Mỗi phần tư vẽ vào
một góc atlas riêng, scissor khoá đúng vùng đó.
  Đèn đổ bóng được cả khi card không có ray tracing: từ surface, một đường march
  trên depth buffer đi về phía đèn và dừng ở mẫu đầu tiên nằm sau thứ depth buffer
  đang giữ; point và spot chung một đường. Decal đã có: `World::stamp_decal` pin một mark
  vào surface, co lại rồi rời đi; crate vỡ để lại vệt cháy dưới chân.
- **Vật lý:** đã có ragdoll (bấm Ragdoll để ngã, đứng dậy lại), nước cho vật nổi, crate vỡ khi bị
  đánh nhanh và xe arcade: lại gần xe thì cần Walk lái nó, và bốn cái bánh roll theo tốc độ,
  steer thì xoay bánh trước. Vải đã có dạng mass-spring rủ xuống sàn
  và render thành mesh dựng lại mười lần mỗi giây.
- **Mạng:** đã mã hóa, và có bù trễ: mỗi actor giữ vài giây vị trí (`position_at`) nên
  cú bắn soi lại đúng chỗ mục tiêu đứng lúc bóp cò. Đã thử giữa các world giả lập cùng
  một máy, kể cả với mạng xấu, và giữa hai program thật qua UDP loopback
  (`games/rivet/tests/online.rs`: một program host, một guest join và chơi chung,
  chạy bằng `--ignored` vì loopback rớt gói khi máy bận — máy quiet thì pass trong
  ~10 giây).
- **Công cụ:** đã có cửa sổ chỉnh sửa mức (`rivet --edit`: menu, outliner, viewport 3D, panel Details, content browser),
  tab **Sequencer** kéo-thả cho cinematic (scrub, play, kéo key/event/sound theo thời gian, lưu lại file), tab
  **Sculpt** nặn địa hình bằng chuột (kéo trong viewport để nâng hoặc hạ đất, chỉnh bán kính và lực) và tab
  **Blueprint** nối node bằng dây (thêm node Print/Wait/Move, kéo dây từ pin này sang pin khác, nút Run chạy thử
  graph ngay trong editor, lưu và nạp graph thành file RON).
  Engine đã có track camera, nhân vật, event và sound cho một cảnh, và `cinematic_edit` ở terminal để thêm, bỏ, đổi
  event/sound/key và cả track.
- **Nền tảng:** mới chạy thử trên Linux, với card NVIDIA và AMD. Mã dùng được trên Windows và macOS về nguyên tắc, nhưng
  chưa thử. Chưa hỗ trợ điện thoại và máy console.
- **Game đã lưu:** vị trí, thuộc tính, vận tốc, hẹn giờ và biến của script đều còn;
  hiệu ứng và sound ngắn đang dở cũng còn — save ghi lại và nạp về lại.
