# Kế hoạch: App chụp/quay màn hình kiểu CleanShot X, viết bằng Rust (Windows + macOS)

> Tên tạm: **Snapr**. Mục tiêu: có các chức năng chính của CleanShot X, chạy native trên Windows 10/11 và macOS 12+, phần lõi viết bằng Rust.

> **Cập nhật (quyết định đã chốt):** UI viết bằng **Rune** (https://github.com/anomalyco/rune), không dùng Tauri. Mã nguồn mở, giấy phép **MIT**. Hỗ trợ tối thiểu **macOS 13** và Windows 10 1903+. Rune được **ghim cố định một commit** (xem `docs/RUNE.md`). Phần "Kiến trúc" bên dưới là phương án ban đầu, giữ lại để tham khảo; cấu trúc thực tế nằm trong `README.md`.

---

## 1. CleanShot X có những chức năng gì

CleanShot X là app chỉ có trên macOS. Các nhóm chức năng chính:

### 1.1 Chụp màn hình (Capture)
| Chức năng | Mô tả |
|---|---|
| Capture Area | Kéo chọn vùng, có crosshair, kính lúp (magnifier), hiển thị kích thước px, giữ Shift/Option để khóa tỉ lệ hoặc resize vùng |
| Capture Window | Hover để chọn cửa sổ, tùy chọn giữ bóng (shadow), nền trong suốt hoặc nền màu/ảnh |
| Capture Fullscreen | Một màn hình hoặc tất cả màn hình |
| Capture Previous Area | Chụp lại đúng vùng lần trước |
| Scrolling Capture | Tự cuộn và ghép thành ảnh dài |
| Self-timer | Hẹn giờ 3/5/10 giây |
| Freeze screen | Đóng băng màn hình trước khi chọn vùng (để chụp menu, tooltip) |
| All-in-One mode | Một phím tắt mở chế độ chọn vùng, kèm thanh chọn kiểu chụp/quay |
| Hide desktop icons / notifications | Ẩn icon desktop và thông báo khi chụp |
| Capture Text (OCR) | Chọn vùng rồi copy text nhận dạng được, có tùy chọn giữ xuống dòng |
| Pin to screen | Ghim ảnh nổi trên mọi cửa sổ, chỉnh độ mờ, khóa (click xuyên qua) |

### 1.2 Quay màn hình (Recording)
- Quay **video MP4** hoặc **GIF**, theo vùng, cửa sổ hoặc toàn màn hình
- Ghi âm micro và âm thanh hệ thống
- Webcam overlay (bong bóng camera, đổi vị trí và kích thước)
- Hiển thị click chuột và phím đã bấm (keystroke overlay)
- Ẩn con trỏ, bật Do Not Disturb khi quay
- Chọn FPS, chất lượng, độ phân giải
- Trình sửa video sau khi quay: cắt đầu/cuối (trim), đổi chất lượng, tắt tiếng, xuất GIF

### 1.3 Quick Access Overlay
- Sau khi chụp, thumbnail nổi ở góc màn hình
- Kéo thả thẳng vào app khác (Slack, Finder…)
- Nút nhanh: Copy, Save, Annotate, Upload, Pin, Close
- Tự đóng sau N giây, có thể xếp chồng nhiều ảnh

### 1.4 Annotate (trình chỉnh sửa ảnh)
- Mũi tên (nhiều kiểu), đường thẳng, hình chữ nhật, ellipse
- Text (nhiều style, có viền/nền)
- Bút vẽ tự do, highlighter
- **Blur / Pixelate** (che thông tin nhạy cảm)
- **Counter**: số thứ tự 1, 2, 3… cho hướng dẫn từng bước
- **Spotlight**: làm tối mọi thứ trừ vùng chọn
- Crop, xoay; thêm **background** (padding, nền gradient/wallpaper, bo góc, bóng đổ)
- Undo/redo, đổi màu/độ dày, chỉnh sửa lại object đã vẽ
- Ghép ảnh (kéo thêm ảnh vào canvas)

### 1.5 Cloud & chia sẻ
- Upload ảnh/video lên CleanShot Cloud, trả về link ngắn
- Link có mật khẩu, tự hủy sau thời gian
- Custom domain, branding (gói Pro)

### 1.6 Tiện ích khác
- **History**: xem lại các ảnh/video đã chụp (mặc định khoảng 1 tháng)
- Phím tắt global tùy chỉnh cho mọi hành động
- Cấu hình nơi lưu, định dạng (PNG/JPG/WebP…), mẫu tên file, Retina 1x/2x
- Icon trên menu bar (tray), chạy cùng hệ thống

---

## 2. Phạm vi sản phẩm (MVP → v1 → v2)

| Mức | Chức năng |
|---|---|
| **MVP** | Area/Window/Fullscreen capture, multi-monitor + HiDPI, global hotkeys, tray, Quick Access Overlay, copy/save, annotate cơ bản (arrow, rect, text, blur, crop), settings |
| **v1** | Recording MP4/GIF + audio, OCR, Pin, history, previous area, self-timer, freeze screen, background tool, counter/spotlight/highlighter, auto-update |
| **v2** | Scrolling capture, webcam overlay, click/keystroke overlay, video trim editor, cloud upload (S3-compatible hoặc backend riêng), All-in-One mode |

---

## 3. Lựa chọn công nghệ

### 3.1 Khung ứng dụng (khuyến nghị)

**Tauri v2 (Rust backend) + frontend web (TypeScript, Svelte/Solid) cho giao diện editor/settings.**

Lý do:
- Tauri v2 đã có sẵn tray, multi-window, cửa sổ trong suốt, global shortcut, updater, autostart, đóng gói/ký số cho cả Windows và macOS.
- Editor annotate cần nhiều UI (toolbar, color picker, text editing, kéo thả object): làm bằng Canvas/Konva trên webview nhanh hơn nhiều so với tự viết bằng GUI Rust thuần.
- Toàn bộ phần nặng (chụp, encode, OCR, ghép ảnh, upload, lưu trữ) nằm trong Rust.
- Có dự án mã nguồn mở tham khảo kiến trúc tương tự: **Cap** (Rust + Tauri, screen recorder).

Phương án thay thế nếu muốn **100% Rust**: `winit` + `wgpu`/`vello` hoặc `tiny-skia` để vẽ, UI bằng **Slint** hoặc **iced**. Nhẹ hơn và không phụ thuộc webview, nhưng tốn công gấp 2–3 lần cho editor và settings. Có thể giữ hướng lai: overlay chọn vùng viết native (winit + wgpu) để có độ trễ thấp nhất, phần còn lại dùng Tauri.

### 3.2 Thư viện theo chức năng

| Chức năng | macOS | Windows | Crate chung / ghi chú |
|---|---|---|---|
| Chụp ảnh | ScreenCaptureKit (`screencapturekit` crate / `objc2`), CGWindowList fallback | Windows.Graphics.Capture, DXGI Desktop Duplication (`windows` crate) | `xcap` cho bản đầu, sau đó viết backend riêng |
| Liệt kê cửa sổ, lấy bounds | CGWindowListCopyWindowInfo, Accessibility API | EnumWindows, DwmGetWindowAttribute (bỏ viền vô hình) | trait `WindowProvider` |
| Quay video | ScreenCaptureKit stream → VideoToolbox (H.264/HEVC) qua AVAssetWriter | WGC → Media Foundation (H.264, hardware encoder) | `scap` để tham khảo; fallback `ffmpeg-next` |
| Âm thanh hệ thống | ScreenCaptureKit audio (macOS 13+) | WASAPI loopback | micro: `cpal` |
| GIF | — | — | `gifski` (chất lượng cao) |
| Webcam | AVFoundation | Media Foundation | `nokhwa` |
| OCR | Vision framework (VNRecognizeTextRequest) | Windows.Media.Ocr | fallback `ocrs` (pure Rust) |
| Global hotkey | | | `global-hotkey` / `tauri-plugin-global-shortcut` |
| Tray | | | `tray-icon` (có sẵn trong Tauri) |
| Clipboard (ảnh + file) | NSPasteboard | CF_DIB / CF_HDROP | `arboard` + native cho copy file |
| Drag & drop ra ngoài | NSDraggingSource | DoDragDrop (OLE) | `drag` crate (của nhóm Cap/CrabNebula) |
| Bắt click/phím (overlay) | CGEventTap | SetWindowsHookEx (LL hooks) | `rdev` hoặc tự viết |
| Ẩn icon desktop | `defaults write com.apple.finder CreateDesktop` hoặc cửa sổ phủ | phủ cửa sổ hình nền phía trên icon | |
| Xử lý ảnh | | | `image`, `tiny-skia`, `fast_image_resize` |
| Ghép scrolling | | | so khớp hàng pixel / template matching tự viết |
| Lưu trữ history | | | `rusqlite` (SQLite) + thư mục thumbnail |
| Config | | | `serde` + TOML/JSON |
| Upload | | | `reqwest`, `aws-sdk-s3` hoặc `rust-s3` |
| Log / lỗi | | | `tracing`, `anyhow`/`thiserror` |

---

## 4. Kiến trúc

Cargo workspace:

```
snapr/
├─ crates/
│  ├─ snapr-core/        # kiểu dữ liệu chung: Rect, Display, Frame, cấu hình, lỗi
│  ├─ snapr-capture/     # trait ScreenCapturer + impl mac/win (ảnh tĩnh)
│  ├─ snapr-record/      # pipeline quay: capture stream → encoder → muxer, audio
│  ├─ snapr-ocr/         # trait OcrEngine + Vision / Windows.Media.Ocr / ocrs
│  ├─ snapr-annotate/    # mô hình tài liệu annotate (shapes, layers) + render bằng tiny-skia
│  ├─ snapr-scroll/      # ghép ảnh scrolling capture
│  ├─ snapr-platform/    # hotkey, quyền hệ thống, ẩn icon, DND, clipboard, drag-out
│  ├─ snapr-storage/     # history (SQLite), quản lý file, đặt tên file
│  └─ snapr-cloud/       # upload, link chia sẻ
├─ app/
│  ├─ src-tauri/         # Tauri app: commands, quản lý cửa sổ, tray, state
│  └─ ui/                # frontend: overlay chọn vùng, quick access, editor, settings, history
└─ server/ (v2)          # backend cloud tùy chọn (axum + S3 + Postgres)
```

Nguyên tắc:
- Mỗi chức năng phụ thuộc OS nằm sau một **trait**, impl được chọn bằng `#[cfg(target_os = ...)]`. Code app không gọi API OS trực tiếp.
- **Render annotate ở Rust** (`snapr-annotate` + `tiny-skia`) để ảnh xuất ra giống nhau ở mọi nơi. Frontend chỉ chỉnh sửa mô hình JSON và hiển thị preview. File dự án `.snapr` (JSON + ảnh gốc) cho phép mở lại và sửa tiếp.
- Truyền ảnh lớn giữa Rust và webview qua custom protocol (`snapr://frame/<id>`), không encode base64 qua IPC.
- Overlay chọn vùng: một cửa sổ trong suốt, không viền, luôn trên cùng **cho mỗi màn hình**. Ảnh nền là frame đã chụp sẵn (tức là "freeze"), nên lúc người dùng chọn vùng xong chỉ cần crop, không phải chụp lại.

### Luồng chụp vùng
```
Hotkey → chụp nhanh tất cả màn hình (giữ trong RAM)
      → mở overlay trên mỗi màn hình (hiển thị frame + crosshair + magnifier + bounds cửa sổ)
      → người dùng chọn vùng/cửa sổ → crop theo scale factor của màn hình
      → lưu file + ghi history → Quick Access Overlay
      → (Annotate | Copy | Save | Pin | Upload | kéo thả)
```

---

## 5. Lộ trình triển khai (ước lượng cho 1–2 dev)

| Giai đoạn | Thời gian | Nội dung | Kết quả |
|---|---|---|---|
| **0. Spike kỹ thuật** | 1–2 tuần | Tauri v2 + tray + hotkey; chụp fullscreen ở cả 2 OS; overlay trong suốt đa màn hình với DPI khác nhau | Biết chắc stack chạy được, ra quyết định Tauri hay native overlay |
| **1. Capture core** | 3 tuần | Area/Window/Fullscreen, multi-monitor, HiDPI, magnifier, previous area, self-timer, quyền macOS (Screen Recording) | Chụp và lưu file ổn định |
| **2. Quick Access + Clipboard** | 2 tuần | Thumbnail nổi, copy/save, drag-out, settings (thư mục, định dạng, tên file, hotkey) | **MVP dùng được hằng ngày** |
| **3. Annotate editor** | 4 tuần | Mô hình document, arrow/rect/ellipse/line/text/pen/highlighter/blur/pixelate/counter/spotlight, crop, undo/redo, background tool, xuất ảnh | Editor đầy đủ |
| **4. Pin + OCR + History** | 2 tuần | Pin cửa sổ nổi, OCR 2 nền tảng, history có SQLite + thumbnail | |
| **5. Recording** | 4–5 tuần | Quay vùng/cửa sổ/màn hình, encode phần cứng, audio mic + hệ thống, GIF bằng gifski, ẩn cursor, DND | **v1** |
| **6. Đóng gói & phát hành** | 1–2 tuần | Ký số + notarize (macOS), MSI/NSIS + code signing (Windows), auto-update, crash report | Bản cài phát hành được |
| **7. Nâng cao** | 6–8 tuần | Scrolling capture, webcam, click/keystroke overlay, video trim editor, All-in-One mode | |
| **8. Cloud** | 3–4 tuần | Upload S3-compatible (người dùng tự cấu hình) trước; backend riêng (link ngắn, mật khẩu, hết hạn) sau | **v2** |

Tổng: khoảng **3 tháng tới v1**, **5–6 tháng tới v2**.

---

## 6. Rủi ro và cách xử lý

| Rủi ro | Cách xử lý |
|---|---|
| Quyền trên macOS (Screen Recording, Accessibility, Mic, Camera); macOS 15 hỏi lại quyền định kỳ | Màn hình onboarding kiểm tra quyền, deep link vào System Settings, ưu tiên ScreenCaptureKit + `SCContentSharingPicker` khi có thể |
| Multi-monitor có scale khác nhau (100%/150%, Retina + màn ngoài) | Lưu mọi tọa độ ở physical pixels kèm scale factor; viết test cho phép chuyển đổi tọa độ; test sớm từ giai đoạn 0 |
| Overlay chậm hoặc nháy khi mở | Chụp trước rồi mới mở overlay; tạo sẵn cửa sổ overlay và ẩn đi, chỉ hiện khi cần |
| Window capture trên Windows bị viền vô hình hoặc cửa sổ bị che | Dùng `DWMWA_EXTENDED_FRAME_BOUNDS`; chụp riêng cửa sổ bằng WGC thay vì crop từ màn hình |
| Encode video khác nhau giữa 2 OS | Trait `Encoder` chung; native encoder là mặc định, `ffmpeg` làm fallback (chú ý license LGPL) |
| Scrolling capture ghép sai với nội dung động | Cho người dùng tự cuộn (giống CleanShot), so khớp theo hàng pixel, cho phép dừng hoặc chỉnh tay |
| Webview nặng RAM khi chạy nền | Đóng cửa sổ editor/settings khi không dùng; app nền chỉ giữ tray + hotkey |
| Thương hiệu | Không dùng tên, icon hay giao diện của CleanShot X; tự thiết kế UI riêng |

---

## 7. Việc cần làm ngay (giai đoạn 0)

1. Khởi tạo workspace Cargo + Tauri v2 app với tray và một global hotkey.
2. `snapr-capture`: chụp tất cả màn hình bằng `xcap`, trả về `Vec<(DisplayInfo, RgbaImage)>`.
3. Mở overlay trong suốt trên mỗi màn hình, vẽ ảnh đã chụp làm nền, kéo chọn vùng, crop đúng theo scale factor.
4. Copy kết quả vào clipboard và lưu ra Desktop.
5. Chạy thử trên: macOS Retina + màn ngoài 1x, Windows 150% + màn 100%.
6. Thiết lập CI (GitHub Actions) build cho `macos-latest` và `windows-latest`.

## 8. Câu hỏi cần chốt
- UI bằng Tauri (webview) hay 100% Rust (Slint/iced)?
- Có cần Linux không (sau này)?
- Cloud: dùng S3 do người dùng cấu hình, hay tự làm backend?
- Phiên bản OS tối thiểu: macOS 12.3+ (ScreenCaptureKit) và Windows 10 1903+ (Windows.Graphics.Capture)?
- Miễn phí/mã nguồn mở hay bán bản quyền?
