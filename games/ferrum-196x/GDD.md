# FERRUM 196X — GDD v0.1 (2026-12-15)

Asymmetric action arena / MOBA trên Ferrum engine. Nguồn: ý tưởng user.

## High Concept
- Thể loại: MOBA / Asymmetric Action Arena — góc nhìn thứ 3 (third-person).
- Bản đồ: toàn thành phố mở (open-city), di chuyển đa tầng, tận dụng địa hình đô thị.
- Cảm hứng: **Gantz** (tàn khốc, sinh tồn, vũ khí công nghệ cao vs quái vật dị hợm) · **Evolve** (săn đuổi, tiến hóa) · **Dota** (chiều sâu chiến thuật, trang bị).
- Art: **Retro-Futurism** — công nghệ 60s tươi sáng (Fantastic Four) + hoang tàn, cơ khí bụi bặm (Fallout 4).

## Phe phái & Điều kiện thắng

### The Hunters (phe Con Người)
- Phối hợp đồng đội, truy lùng, kiểm soát bản đồ, đẩy mạnh trang bị.
- Farm quái vật con / tổ quái phụ → tiền thưởng + kinh nghiệm.
- Mua vũ khí công nghệ cao, giáp trụ, phương tiện cơ giới (khu quân sự / trạm tiếp tế).
- **Thắng:** phá hủy hoàn toàn các Tổ quái (Nests), hoặc tiêu diệt toàn bộ đội hình quái trước khi chúng tiến hóa / chiếm đóng xong.

### The Anomalies (phe Quái Vật)
- Ẩn nấp, phục kích, sinh tồn giai đoạn đầu → càn quét áp đảo giai đoạn cuối.
- Săn người dân / mục tiêu yếu → ăn thịt → tích sinh khối (biomass) → **tiến hóa** (đổi ngoại hình + bộ kỹ năng).
- Phá hủy cơ sở hạ tầng thành phố để làm suy yếu phe Người.
- **Thắng:** hấp thụ thành công năng lượng Nhà máy hạt nhân + quét sạch phe Con Người.

## Class System
- Mỗi phe có class riêng: Đỡ đòn / Sát thương / Hỗ trợ / Trinh sát–Sát thủ (vai trò đề xuất).
- Đội hình phải phối hợp để khắc chế đối phương.
- Open: danh sách class cụ thể mỗi phe — đề xuất ở Phase 4, user chốt.

## Điểm nhấn bản đồ
- Kiến trúc: chọc trời bo tròn, bảng hiệu neon cổ điển, xe bay, máy móc hạt nhân, khu phố đổ nát.
- Khu dân cư / ổ chuột: quái con + người dân — nguồn tài nguyên cho cả hai phe.
- Khu quân sự / trạm tiếp tế: shop trang bị + gọi phương tiện (Hunters).
- Nhà máy hạt nhân / Tổ quái (Nests): điểm nóng giao tranh late-game, quyết định cục diện.

## Ánh xạ vào Ferrum engine
| Need | Engine có gì |
|---|---|
| TPS controller + camera | ferrum_engine + physics (rapier); camera rig mới |
| Thành phố đa tầng | static meshes + physics, level RON |
| Phương tiện | `Car` prop (props.rs) arcade — mở rộng |
| Tiến hóa (đổi hình) | morph targets + model swap; animation clips |
| State machine / blend | motion.rs blend tree + conditions |
| Network | ferrum_net: host/join, relay, lag compensation (`record_history`/`position_at`) |
| Models | RON text models + glb import + auto_rig + check_anim |
| Sound | text assets (`sound = sine(...)`), momentary fanfares |
| HUD/UI | egui (editor đang dùng; in-game HUD cần survey — Phase 0) |

## Quyết định đã chốt (user, 2026-12-15)
- **Đội hình: 6 Hunters vs 3 Anomalies.**
- **Tiến hóa: 3 tầng.** Anomaly chết → phạt điểm kinh nghiệm + hồi sinh về trụ chính.
- **Xe cộ: người chơi lái được** — lên/xuống xe, lái (Fortnite-style).
- **Người dân: AI có alert** — kêu cứu → báo động phe Hunters gần đó (mạng cảnh báo sớm).
- Độ dài trận: ~15–20 phút (đề xuất, chỉnh được).
- Milestone đầu: single-player + AI bots, network sau (Phase 6).

## Pipeline
Xem `PLAN.md` — Phase 0→9, mỗi slice một commit + push.