//! What the editor says, in English and in Vietnamese.

use std::{
    collections::HashMap,
    env,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    English,
    Vietnamese,
}

static IS_VIETNAMESE: AtomicBool = AtomicBool::new(false);

impl Language {
    pub fn set(self) {
        IS_VIETNAMESE.store(self == Self::Vietnamese, Ordering::Relaxed);
    }

    pub fn now() -> Self {
        if IS_VIETNAMESE.load(Ordering::Relaxed) { Self::Vietnamese } else { Self::English }
    }

    /// The language of the computer.
    pub fn usual() -> Self {
        let set =
            ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| env::var(name).ok().filter(|x| !x.is_empty()));
        if set.is_some_and(|set| set.starts_with("vi")) { Self::Vietnamese } else { Self::English }
    }
}

/// The same in the language of the user.
pub fn tr(english: &'static str) -> &'static str {
    // Tests open everything there is, so nothing is forgotten.
    #[cfg(test)]
    assert!(VIETNAMESE.contains_key(english) || is_a_key(english), "`{english}` has no translation");
    match Language::now() {
        Language::English => english,
        Language::Vietnamese => VIETNAMESE.get(english).copied().unwrap_or(english),
    }
}

static VIETNAMESE: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| PAIRS.iter().copied().collect());

#[rustfmt::skip]
const PAIRS: &[(&str, &str)] = &[
    ("Everything", "Tất cả"),
    ("Found everywhere", "Tìm trong tất cả"),
    ("Built in", "Có sẵn"),
    ("Nothing found", "Không tìm thấy gì"),
    ("Sculpt Mesh", "Điêu khắc lưới"),
    ("Drag sculpt", "Điêu khắc theo kéo"),
    ("pose", "Pose"),
    ("Save pose", "Lưu pose"),
    ("Load pose", "Nạp pose"),
    ("Put into the view", "Đặt vào khung nhìn"),
    ("Open this level", "Mở màn chơi này"),
    ("Listen", "Nghe thử"),
    ("Read the file", "Đọc file"),
    ("Open in another program", "Mở bằng chương trình khác"),
    ("Copy the path", "Chép đường dẫn"),
    ("Choose what uses it", "Chọn những vật dùng nó"),
    ("Only warnings", "Chỉ hiện cảnh báo"),
    ("Empty the log", "Xoá nhật ký"),
    ("No messages", "Chưa có gì"),
    ("Nothing is wrong with this level", "Màn chơi không có lỗi nào"),
    ("Nothing is chosen", "Chưa chọn gì"),
    ("chosen", "vật đang chọn"),
    ("Name", "Tên"),
    ("Place", "Nơi đặt"),
    ("Location", "Vị trí"),
    ("Rotation", "Góc xoay"),
    ("Scale", "Đổi cỡ"),
    ("Where it is, in centimetres", "Nó ở đâu, tính bằng xentimét"),
    ("Pitch, yaw and roll in degrees", "Góc ngẩng, góc quay ngang và góc nghiêng, tính bằng độ"),
    ("How big it is along its own axes", "Nó lớn gấp mấy lần theo các trục của chính nó"),
    ("Measures its height from the landscape below, and follows it", "Tính độ cao từ mặt địa hình bên dưới và bám theo nó"),
    ("On the ground", "Bám mặt đất"),
    ("How close the player has to be for it to be there", "Người chơi phải ở gần tới mức nào thì nó mới có mặt"),
    ("Reach", "Tầm nạp"),
    ("as usual", "mặc định"),
    ("As written in the file", "Đúng như trong file"),
    ("Reset", "Đặt lại"),
    ("Back to the usual value", "Về giá trị mặc định"),
    ("None", "Không có"),
    ("Show it in the content", "Chỉ ra trong phần nội dung"),
    ("From", "Từ"),
    ("At least", "Ít nhất"),
    ("At most", "Nhiều nhất"),
    ("Save what you have changed?", "Lưu những gì đã thay đổi?"),
    ("New level", "Màn chơi mới"),
    ("without saving, everything since the last time is lost.", "nếu không lưu, mọi thay đổi từ lần lưu trước sẽ mất."),
    ("Save", "Lưu"),
    ("Do not save", "Không lưu"),
    ("Go back", "Quay lại"),
    ("Save the level as", "Lưu màn chơi thành"),
    ("This is not a path inside the content of the game.", "Đây không phải là đường dẫn trong thư mục nội dung của game."),
    ("There is such a file already. It will be replaced.", "Đã có file này rồi. Nó sẽ bị thay thế."),
    ("A path inside the content of the game.", "Đường dẫn trong thư mục nội dung của game."),
    ("Open a level", "Mở màn chơi"),
    ("Keys and mouse", "Phím và chuột"),
    ("Good", "Đã hiểu"),
    ("Saved", "Đã lưu"),
    ("Save this file first, or take back what you have changed.", "Hãy lưu file đang mở trước, hoặc bỏ những thay đổi của nó."),
    ("Level", "Màn chơi"),
    ("Details", "Chi tiết"),
    ("Whole level", "Cả màn chơi"),
    ("Add", "Thêm"),
    ("Paste", "Dán"),
    ("Play from here", "Chơi từ đây"),
    ("File", "Tệp"),
    ("Open a level…", "Mở màn chơi…"),
    ("Save as…", "Lưu thành…"),
    ("Read the level as text", "Đọc màn chơi dạng văn bản"),
    ("Quit", "Thoát"),
    ("Edit", "Sửa"),
    ("View", "Xem"),
    ("Show what is chosen", "Nhìn vào vật đang chọn"),
    ("Icons of lamps, sounds and the like (G)", "Biểu tượng của đèn, âm thanh… (G)"),
    ("Ray tracing", "Dò tia (ray tracing)"),
    ("List of the level", "Danh sách vật thể"),
    ("Content", "Nội dung"),
    ("Text", "Văn bản"),
    ("Log", "Nhật ký"),
    ("Problems", "Lỗi"),
    ("Sequencer", "Bộ dựng phim"),
    ("Sculpt", "Nặn đất"),
    ("Blueprint", "Sơ đồ logic"),
    ("Delete node", "Xoá node"),
    ("Lines said:", "Câu đã nói:"),
    ("Load", "Nạp"),
    ("Pull a wire from pin to pin.", "Kéo một dây từ pin này sang pin khác."),
    ("Reset run", "Chạy lại từ đầu"),
    ("Run", "Chạy"),
    ("Save graph", "Lưu sơ đồ"),
    ("Preview", "Xem trước"),
    ("Reset paint", "Xoá nét đã nặn"),
    ("Turn Sculpt on, then drag in the viewport to raise or lower the ground under the pointer.", "Bật Nặn đất rồi kéo trong khung nhìn để nâng hoặc hạ mặt đất dưới con trỏ."),
    ("Nothing but the level", "Chỉ hiện màn chơi"),
    ("Help", "Trợ giúp"),
    ("Save (Ctrl+S)", "Lưu (Ctrl+S)"),
    ("Undo", "Hoàn tác"),
    ("Redo", "Làm lại"),
    ("Undo (Ctrl+Z)", "Hoàn tác (Ctrl+Z)"),
    ("Redo (Ctrl+Y)", "Làm lại (Ctrl+Y)"),
    ("Select (Q)", "Chọn (Q)"),
    ("Move (W)", "Di chuyển (W)"),
    ("Turn (E)", "Xoay (E)"),
    ("Scale (R)", "Đổi cỡ (R)"),
    ("Along the axes of the thing (X)", "Theo các trục của vật (X)"),
    ("Along the axes of the world (X)", "Theo các trục của thế giới (X)"),
    ("Steps for moving", "Bước khi di chuyển"),
    ("Steps for turning", "Bước khi xoay"),
    ("Steps for scaling", "Bước khi đổi cỡ"),
    ("Add something", "Thêm vào màn chơi"),
    ("Stop (F5)", "Dừng (F5)"),
    ("Stop", "Dừng"),
    ("Play (F5)", "Chơi (F5)"),
    ("Play", "Chơi"),
    ("What the view shows", "Khung nhìn hiện gì"),
    ("How fast the camera flies", "Tốc độ bay của camera"),
    ("actors", "vật thể"),
    ("Click into the view to play. Shift+F1 frees the mouse, F5 stops.", "Bấm vào khung nhìn để chơi. Shift+F1 thả chuột, F5 dừng."),
    ("Right mouse button and WASD: fly.  Click: choose.  Drag things here from the content.", "Chuột phải và WASD: bay.  Bấm: chọn.  Kéo nội dung thả vào đây."),
    ("W E R: move, turn, scale.  Alt while pulling: copy.  F: show.  End: down to the ground.", "W E R: di chuyển, xoay, đổi cỡ.  Giữ Alt khi kéo: tạo bản sao.  F: nhìn vào.  End: hạ xuống đất."),
    ("Cut", "Cắt"),
    ("Copy", "Chép"),
    ("Duplicate", "Nhân đôi"),
    ("Delete", "Xoá"),
    ("Move", "Di chuyển"),
    ("Turn", "Xoay"),
    ("Choose everything", "Chọn tất cả"),
    ("Drop to the ground", "Hạ xuống đất"),
    ("Level settings", "Cài đặt màn chơi"),
    ("Shapes", "Hình khối"),
    ("Lamps, joints and others", "Đèn, khớp nối và thứ khác"),
    ("From this game", "Của game này"),
    ("Scripts", "Script"),
    ("Other levels", "Màn chơi khác"),
    ("Or drag something here from the content.", "Hoặc kéo thả từ phần nội dung."),
    ("Show", "Nhìn vào"),
    ("Read the script", "Đọc script"),
    ("Rename", "Đổi tên"),
    ("Save the file", "Lưu file"),
    ("Back to what is on disk", "Trở về như trên đĩa"),
    ("lines", "dòng"),
    ("Double click a file to read it here", "Bấm đúp vào một file để đọc ở đây"),
    ("What players may get to see", "Người chơi có thể thấy tên này"),
    ("Rules of the game", "Luật chơi"),
    ("Player", "Người chơi"),
    ("What the player is, put where the PlayerStart stands", "Người chơi là lớp nào, được đặt ở chỗ PlayerStart"),
    ("Played from the beginning", "Phát từ đầu màn chơi"),
    ("Menu", "Menu"),
    ("What the Escape key shows", "Hiện ra khi bấm phím Esc"),
    ("Whatever falls below this height is gone, in centimetres", "Thứ gì rơi xuống dưới độ cao này sẽ biến mất, tính bằng xentimét"),
    ("Lowest place", "Đáy"),
    ("Quick save", "Lưu nhanh"),
    ("Whether F6 saves the game and F7 goes on from there", "Phím F6 có lưu game và F7 có chơi tiếp từ đó hay không"),
    ("Always on the screen", "Luôn hiện trên màn hình"),
    ("Shows another one", "Hiện thêm một cái nữa"),
    ("Size", "Kích thước"),
    ("Only keeps what is near the player. For levels that are too big to be there all at once.", "Chỉ giữ những gì ở gần người chơi. Dành cho màn chơi quá lớn để nạp hết một lúc."),
    ("Load by distance", "Nạp theo vùng"),
    ("Speed", "Tốc độ"),
    ("Search", "Tìm"),
    ("Taken in from disk:", "Đã nhận từ đĩa:"),
    ("Changed here and on disk, the file wins:", "Vừa sửa ở đây vừa sửa trên đĩa, lấy theo file:"),
    ("Changed on disk:", "Đã đổi trên đĩa:"),
    ("This text does not describe any actors.", "Đoạn chữ này không mô tả vật thể nào."),
    ("Model", "Mô hình"),
    ("Script", "Script"),
    ("Effect", "Hiệu ứng"),
    ("Sound", "Âm thanh"),
    ("Music", "Nhạc"),
    ("Material", "Vật liệu"),
    ("Landscape", "Địa hình"),
    ("Motion", "Chuyển động"),
    ("Interface", "Giao diện"),
    ("Texture", "Hoạ tiết"),
    ("Picture", "Ảnh"),
    ("Font", "Phông chữ"),
    ("Shape", "Hình khối"),
    ("Class", "Lớp"),
    ("Looking around", "Nhìn quanh"),
    ("Right button", "Chuột phải"),
    ("Look, and fly with W A S D Q E", "Nhìn quanh, bay bằng W A S D Q E"),
    ("Wheel", "Con lăn"),
    ("Closer or further; faster or slower while flying", "Tới gần hoặc ra xa; khi đang bay thì nhanh hoặc chậm hơn"),
    ("Middle button", "Chuột giữa"),
    ("Slide sideways", "Trượt ngang dọc"),
    ("Alt + left button", "Alt + chuột trái"),
    ("Go around what is in the middle", "Đi vòng quanh thứ ở giữa hình"),
    ("Choosing", "Chọn"),
    ("Click", "Bấm"),
    ("Choose; with Ctrl or Shift, more than one", "Chọn; giữ Ctrl hoặc Shift để chọn nhiều vật"),
    ("Drag over nothing", "Kéo từ chỗ trống"),
    ("Choose everything in a frame", "Chọn mọi thứ trong khung"),
    ("Choose nothing", "Bỏ chọn"),
    ("Changing", "Thay đổi"),
    ("Move, turn, scale", "Di chuyển, xoay, đổi cỡ"),
    ("Along the world or along the thing", "Theo trục của thế giới hoặc của vật"),
    ("Smaller or larger steps", "Bước nhỏ hơn hoặc lớn hơn"),
    ("Alt + pull", "Alt + kéo"),
    ("Pull at a copy", "Kéo ra một bản sao"),
    ("Esc while pulling", "Esc khi đang kéo"),
    ("Take it back", "Bỏ lần kéo này"),
    ("Down to the ground", "Hạ xuống đất"),
    ("Duplicate, delete, rename", "Nhân đôi, xoá, đổi tên"),
    ("Copy and paste, also as text from a level file", "Chép và dán, dán được cả đoạn chữ lấy từ file màn chơi"),
    ("Everything else", "Những thứ khác"),
    ("Play and stop", "Chơi và dừng"),
    ("Free the mouse while playing", "Thả chuột khi đang chơi"),
    ("Icons on and off", "Bật tắt biểu tượng"),
];

/// Names of keys are the same everywhere.
#[cfg(test)]
fn is_a_key(text: &str) -> bool {
    text.split(' ').all(|word| word.len() < 2 || word.split('+').all(|key| key.len() < 6 && key != "pull"))
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, fs};

    use super::*;

    /// What the first text in quotes of a call is used for.
    const CALLS: [&str; 10] = [
        "tr(",
        "tab(ui, ",
        "menu_item(ui, ",
        "IconButton::new(",
        "snap_button(ui, ",
        "document.change(",
        "document.insert(",
        "document.remove(",
        "document.set_settings(",
        "work.add(",
    ];

    #[test]
    fn everything_is_said_in_vietnamese() {
        let mut texts = HashSet::new();
        for file in fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            let path = file.unwrap().path();
            let code = fs::read_to_string(&path).unwrap();
            let code = code.split("#[cfg(test)]\nmod tests").next().unwrap();
            if ["tests.rs", "document.rs", "ron_text.rs"].iter().any(|name| path.ends_with(name)) {
                continue;
            }
            for call in CALLS {
                for (at, _) in code.match_indices(call) {
                    let rest = &code[at + call.len()..];
                    // The text has to be one of the first arguments.
                    let end = rest.find([')', ';', '{', '&']).unwrap_or(rest.len());
                    let Some((_, text)) = rest[..end].split_once('"') else { continue };
                    if let Some((text, _)) = text.split_once('"') {
                        texts.extend(Some(text.to_owned()).filter(|text| !text.is_empty()));
                    }
                }
            }
        }
        assert!(texts.len() > 90, "only {} texts were found", texts.len());
        let known: HashSet<_> = PAIRS.iter().map(|(english, _)| *english).collect();
        assert_eq!(known.len(), PAIRS.len(), "something is there twice");
        let mut missing: Vec<_> = texts.iter().filter(|text| !known.contains(text.as_str())).collect();
        missing.sort();
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
