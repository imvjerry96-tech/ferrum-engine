# FERRUM — quy tắc cho agent

## Dự án
- Engine Rust ở `crates/`, game mẫu `games/rivet`, game đang làm `games/ferrum-196x`.
- Thiết kế: `games/ferrum-196x/GDD.md`. Code và GDD mâu thuẫn thì hỏi người dùng.
- Đơn vị là **cm**, trục **Z** hướng lên. Script: `docs/scripts.md`.

## Lệnh
```bash
cargo build -p ferrum-196x
cargo run -p ferrum-196x -- --check
cargo test -p ferrum-196x
cargo run -p ferrum-196x -- --headless --frames 120 --screenshot shot.png
```

## Cách làm việc
1. Mỗi phiên một việc. Trình kế hoạch ngắn và chờ duyệt.
2. Sửa nhỏ nhất có thể; không sửa `crates/` nếu chưa được đồng ý.
3. Commit sau khi qua build, `--check`, test. **Chỉ push khi người dùng duyệt.**
4. Đổi hình ảnh thì phải chụp và tự xem ảnh. Log không chứng minh được hình đẹp.

## Cấm
- Nới hoặc bỏ luật game để test hay bot "thắng".
- Thêm biến môi trường `F196X_*` mới.
- Dùng khối cơ bản làm đồ họa chính thức.
- Ghi "đã kiểm chứng" cho điều chưa chạy.

## Debug
- Kiểm tra property trong `.ron` trước: nó đè lên mặc định trong code.
- Một thay đổi mỗi lần. Không có tác dụng thì dừng chỉnh, tìm chỗ giá trị bị đè.
- Ba lần thất bại: dừng và báo cáo.
- Gỡ probe và `println!` tạm trước khi commit.
