# FERRUM: Hunt the Evolution
**Game Design Document — phiên bản 1.0**

| Mục | Nội dung |
|---|---|
| Tagline | Hunt the Evolution / Feed or Fall |
| Thể loại | Asymmetric Action Arena (lai MOBA), góc nhìn thứ ba |
| Đội hình | 6 Hunters đấu 3 Anomalies |
| Thời lượng trận | 15–20 phút (đề xuất, chốt sau playtest) |
| Nền tảng | PC Linux (Vulkan), engine Ferrum viết bằng Rust |
| Ngày cập nhật | 28/12/2026 |

Ký hiệu **[Đề xuất]** là nội dung bổ sung, chưa được chốt. Các câu hỏi còn mở nằm ở mục 11.

---

## 1. Tầm nhìn

Tên game lấy từ tiếng Latin *ferrum* (sắt, Fe). Ferrum là pháo đài công nghiệp và hạt nhân cuối cùng của nhân loại, bên ngoài tường thành là vùng chết. Nếu phe Quái chiếm được lò hạt nhân cuối cùng, phản ứng dây chuyền sinh học sẽ xóa sổ loài người.

**Cảm hứng:** *Gantz* (tàn khốc, vũ khí công nghệ cao chống quái vật dị hợm), *Evolve* (săn đuổi, tiến hóa), *Dota* (chiến thuật, trang bị, phối hợp).

### Trụ cột thiết kế [Đề xuất]
Mọi tính năng phải phục vụ ít nhất một trụ cột:

1. **Săn và bị săn.** Thông tin là tài nguyên; hai phe đảo vai khi trận kéo dài.
2. **Tiến hóa thấy được.** Người chơi nhìn là biết đối thủ mạnh lên.
3. **Thành phố ba tầng.** Mái nhà, mặt phố, ngầm và nước đều có lợi thế riêng.
4. **Con dao hai lưỡi.** Mọi sức mạnh lớn đều phải trả giá.

## 2. Vòng lặp và nhịp trận

| Giai đoạn | Hunters | Anomalies |
|---|---|---|
| Đầu trận | Trinh sát, farm quái con, mua trang bị | Ẩn nấp, săn dân, tích sinh khối |
| Giữa trận | Dò và phá tổ | Tiến hóa, phá hạ tầng, tranh nhà máy |
| Cuối trận | Phòng thủ lò, gọi Mecha | Càn quét, gọi Titan |
| Omega Protocol | Trận quyết định, xem mục 8 | |

## 3. Phe phái

| | Hunters (Con người) | Anomalies (Quái vật) |
|---|---|---|
| Lối chơi | Phối hợp, trinh sát, kiểm soát bản đồ | Ngụy trang, phục kích, sau đó áp đảo |
| Tài nguyên | Tiền thưởng, kinh nghiệm | Sinh khối |
| Điều kiện thắng | Phá cả 3 tổ, **hoặc** diệt toàn bộ đội Quái ở cuối trận | Hấp thụ năng lượng hạt nhân và quét sạch phe Người |

**Luật đã chốt**
- Anomaly tiến hóa qua 3 tầng.
- Anomaly chết bị trừ kinh nghiệm và hồi sinh về căn cứ phe mình.
- Người chơi lên, lái và xuống được phương tiện.
- Người dân là AI biết kêu cứu, báo động cho Hunters gần đó.

## 4. Thế giới (1,5 × 1,5 km, ba tầng)

Mục tiêu di chuyển từ căn cứ ra trung tâm: 20–30 giây bằng xe, 45–60 giây đi bộ.

| Khu | Nội dung | Vai trò |
|---|---|---|
| Bắc: North Command HQ | Mua vũ khí, giáp, gọi xe, phóng Tia Vệ tinh | Căn cứ Hunters |
| Trung tâm: công nghiệp và nhà máy hạt nhân | Khoảng trống đủ cho Titan và Mecha | Mục tiêu giữa và cuối trận |
| Đông và Tây: dân cư, thương mại cũ | Hẻm nhỏ, dân thường, ổ quái con | Farm đầu trận |
| Nam: kênh rạch, đầm lầy ô nhiễm | Nước đục, cống ngầm | Lãnh địa phe Quái |

### Ba tổ quái ngụy trang
Không tổ nào phát sáng lộ thiên. Hunters phải dò bằng công nghệ và dấu vết.

| Tổ | Vị trí và ngụy trang | Lợi thế phe Quái | Cách công phá |
|---|---|---|---|
| **Sunken Nest** (Thủy Vực) | Đáy kênh phía Nam, váng dầu và rác | Sân nhà của Abyssal và Plague Spreader; tầm nhìn kém, xe và robot khó vào | Camera Sonar, laser xuyên nước, bẫy điện ven bờ, Tia Vệ tinh làm bốc hơi nước |
| **Skyscraper Nest** (Đỉnh Tháp) | Áp mái hoặc lõi thang máy sập, giống cụm ăng-ten và bồn nước | Sky Terror kiểm soát tầm nhìn; Shapeshifter giả đồ vật; đường bộ lên hẹp | Jet Pack, drone, camera nhiệt, laser bắn tỉa, Tia Vệ tinh |
| **Underground Nest** (Lòng Đất) | Khoang tàu điện và cống dưới trung tâm | Đại bản doanh của Sewer Jumper; **miễn nhiễm Tia Vệ tinh** | Kiếm cận chiến, Robot Combat đi đầu, bẫy bịt cửa cống |

## 5. Anomalies: 10 class

| Nhóm | Class | Kỹ năng chính |
|---|---|---|
| Ám sát, ẩn nấp | Sewer Jumper (Kẻ chui cống) | Dịch chuyển qua hệ thống cống |
| | Shapeshifter (Kẻ biến hình) | Giả dạng đồ vật hoặc người dân |
| | Abyssal (Thủy quái) | Ẩn dưới nước, kéo con mồi xuống |
| | Sky Terror (Ác điểu) | Bay, quan sát, bổ nhào bắt lẻ |
| Kiểm soát, triệu hồi | Plague Spreader (Kẻ gieo rắc) | Bào tử độc diện rộng, lây nhiễm dân |
| | Mind-Controller (Thao túng tâm trí) | Chiếm quyền tạm thời thợ săn hoặc lính |
| | Necro-Biomass (Kẻ chiêu hồn) | Gọi xác sống từ xác dân hoặc quái con |
| Đột biến, áp đảo | Cloner (Kẻ nhân bản) | Tạo bản sao lừa camera, dồn sát thương |
| | Energy Mimic (Kẻ sao chép) | Mô phỏng công nghệ phe Người |
| | Behemoth / Titan | Húc đổ nhà và xe, càn quét trực diện |

## 6. Hunters: nhân vật và công nghệ

### Đội đặc nhiệm FERRUM

| Nhân vật | Vai trò | Xuất thân | Động cơ | Trang bị |
|---|---|---|---|---|
| **Vũ "Bóng Ma Thép"** (Kaelen Voss) | Tiên phong, cận chiến | Cựu kỹ sư tàu điện ngầm, sống sót 3 ngày dưới lòng đất, sẹo phóng xạ tay phải | Báo thù Sewer Jumper; bất đồng với Vance | Kiếm tự độ từ thanh cắt thép, giáp nặng |
| **Elena Rostova** (Valkyrie) | Trinh sát, cơ động | Con gái phi công thử nghiệm thập niên 60, người bay thử đầu tiên mẫu Jet Pack mới | Tìm người thân mất tích ở vùng kênh; chứng minh công nghệ bay | Jet Pack, laser bắn tỉa, drone |
| **Giáo sư Arthur Vance** (The Architect) | Hỏa lực, kiểm soát | Cựu trưởng thiết kế nhà máy, người ký lệnh vận hành lò trước thảm họa | Chuộc lỗi; mỗi lần hiến lò là tự phá di sản | Camera quét, bẫy laser, mã Tia Vệ tinh |
| **Jax Morales** (Rolling Thunder) | Đột kích, cơ giới | Tay đua kiêm thợ độ xe ở Khu Công nghiệp Tây, ở lại khi xưởng gia đình bị phá | Tự do, bảo vệ kẻ yếu, tốc độ | Rolling Ball Bike, Robot Combat |

### Trang bị

| Loại | Trang bị | Công dụng |
|---|---|---|
| Vũ khí | Súng Laser | Tầm xa, xuyên giáp, khắc chế quái bay |
| | Kiếm năng lượng **[Đề xuất đổi tên từ Light Saber]** | Cận chiến, khắc chế clone, xác sống, biến hình |
| | Tia Vệ tinh | Tối thượng, hồi chiêu dài; đốt tổ ngoài trời, ghìm Titan |
| Trinh sát | Camera địa hình (Sonar, Nhiệt) | Phát hiện quái dưới nước, trong cống, đang giả dạng |
| | Bẫy điện, bẫy trọng lực, lưới laser | Chặn cống, bảo vệ lò |
| Cơ động | Jet Pack | Lên mái, không chiến |
| | Rolling Ball Bike (mô-tô một bánh) | Tuần tra tốc độ cao |
| Khí tài | Drone | Trinh sát, bắn hỗ trợ, sửa giáp |
| | Robot Combat | Đi theo đội hình, farm và đẩy đường |
| | Mecha | Đấu tay đôi với Titan cuối trận |

## 7. Hiến tế: canh bạc chiến lược

Tổ quái và lò hạt nhân là **cơ quan sống**, không phải trụ chỉ có thanh máu.

| | Anomalies: hiến 1 tổ | Hunters: hiến 1 lò |
|---|---|---|
| Nhận | Titan | Mecha với pháo plasma và đại kiếm năng lượng |
| Trả giá | Mất tổ và lợi thế địa hình, quái con sinh chậm, hồi sinh lâu, lộ vị trí trên camera | Mất lò, mất điện cục bộ, tê liệt camera và bẫy laser, Tia Vệ tinh hồi lâu hơn |

## 8. Omega Protocol (Last Stand)

**Kích hoạt:** mỗi phe chỉ còn 1 tổ hoặc lò, hoặc hai bên hiến tế cùng lúc.

- **Hồi sinh:** bị khóa, hoặc mỗi người còn đúng 1 mạng.
- **Môi trường:** trời đỏ phóng xạ xen bóng tối mất điện, cao ốc sập chặn đường, kênh cạn vì Tia Vệ tinh, còi báo động liên hồi.
- **Overcharge (Hunters):** rút điện toàn thành, dồn tiền dư vào trang bị; sát thương gấp đôi, giáp nứt vì quá tải.
- **Hive Convergence (Anomalies):** quái con ngừng farm, lao vào quái chủ lực để hồi máu và phóng to tối đa.

### Dead Man's Switch

| Nhân vật | Hy sinh cuối |
|---|---|
| Vance | Kích nổ lò EMP, quét sạch clone và xác sống |
| Kaelen | Cắm kiếm ghim chân Titan |
| Jax | Lao xe quá tải vào điểm yếu của quái |
| Elena | Bay lên khí quyển dẫn đường cho tia laser cuối |

## 9. Định hướng mỹ thuật

**Retro-Futurism:** công nghệ thập niên 60 (*Fantastic Four*) trên nền hoang tàn, cơ khí bụi bặm (*Fallout 4*). Đèn neon cổ điển, cao ốc bo tròn, xe đời cũ, máy móc hạt nhân.

| Vai trò màu [Đề xuất] | Mã |
|---|---|
| Thép | `#2B3238` |
| Gỉ sét | `#8A4B2D` |
| Đèn đường | `#F2A541` |
| Công nghệ người | `#3FC1C9` |
| Sinh học quái | `#A4D65E` |
| Nguy hiểm | `#C8372D` |

**Quy tắc đọc hình [Đề xuất]**
- Nhận ra phe và class chỉ qua bóng dáng, kể cả khi tắt màu.
- Xanh ngọc chỉ dành cho người, xanh lá chỉ dành cho quái.
- HUD theo ảnh concept: thanh hai phe và mục tiêu ở trên, chân dung và kỹ năng góc dưới trái, bản đồ nhỏ góc dưới phải.

## 10. Phạm vi sản xuất [Đề xuất]

**Bản thử đầu tiên (vertical slice):** một góc phố 100 × 100 m ban đêm; Kaelen đấu một Sewer Jumper do máy điều khiển; 3 miệng cống; thắng hoặc thua rõ ràng.

**Đạt khi**
- Người chưa biết dự án nhận ra ai là người, ai là quái.
- Nhân vật đứng, chạy, chém có animation.
- Đánh trúng có hình và tiếng phản hồi.
- Một trận 3 phút chơi được từ đầu đến cuối.

**Chưa làm ở bản thử:** mạng, xe, Jet Pack, Mecha, Titan, hiến tế, bản đồ đầy đủ.

**Sau bản thử:** một trận đủ 3 tổ với bot, rồi thêm class từng cái một, cuối cùng mới đến chơi mạng.

## 11. Câu hỏi cần chốt

| # | Vấn đề | Đề xuất |
|---|---|---|
| 1 | Đội có 6 Hunters nhưng chỉ 4 nhân vật | Cho chọn trùng class, hoặc thêm 2 nhân vật |
| 2 | Quái thắng cần cả hấp thụ **và** quét sạch, hay một trong hai? | Hấp thụ đủ là thắng |
| 3 | Có mấy lò hạt nhân? Hiến "1 lò" cần ít nhất 2, bản đồ mới có 1 nhà máy | Một nhà máy, 3 lõi lò |
| 4 | 1,5 km không khớp mốc đi bộ 45–60 giây nếu HQ ở rìa (khoảng 750 m) | Đặt HQ cách trung tâm 300–450 m |
| 5 | Khu Tây là dân cư (mục 4) hay công nghiệp (ảnh bản đồ, tiểu sử Jax)? | Công nghiệp ở Tây, dân cư ở Đông |
| 6 | Xe của Jax một bánh, ảnh concept vẽ hai bánh | Giữ một bánh |
| 7 | "Light Saber" trùng nhãn hiệu gắn với Star Wars | "Lưỡi cắt Plasma" |
