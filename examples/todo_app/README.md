# todo_app

Ứng dụng backend viết bằng [Loco](https://loco.rs) (framework "Rails for Rust"), gồm model `User` và xác thực bằng JWT. Dữ liệu lưu trong SQLite.

README này hướng dẫn chạy dự án từ đầu bằng Docker.

## Yêu cầu

- Docker kèm Docker Compose v2 (lệnh `docker compose`).
- Daemon Docker đang chạy. Kiểm tra bằng `docker info`.

## Chạy dự án

1. Vào thư mục dự án:

   ```sh
   cd todo_app
   ```

2. Tạo file `.env` chứa khóa bí mật JWT. Biến này **bắt buộc**, thiếu thì `docker compose` báo lỗi:

   ```sh
   echo "JWT_SECRET=$(openssl rand -hex 32)" > .env
   ```

3. Build image và chạy nền:

   ```sh
   docker compose up -d --build
   ```

   Lần build đầu mất vài phút vì phải biên dịch Rust ở chế độ release. Các lần sau nhanh hơn nhờ cache.

4. Kiểm tra ứng dụng chạy chưa:

   ```sh
   curl http://localhost:5150/_ping
   # {"ok":true}
   ```

## Lệnh thường dùng

| Việc cần làm | Lệnh |
|---|---|
| Xem log | `docker compose logs -f` |
| Dừng ứng dụng | `docker compose down` |
| Build lại sau khi sửa code | `docker compose up -d --build` |
| Xóa luôn dữ liệu (SQLite) | `docker compose down -v` |

## Dữ liệu

Container chạy ở môi trường `production`. Database SQLite nằm ở volume Docker `app-data` (đường dẫn `/data` trong container), nên dữ liệu **không mất** khi dừng hay tạo lại container. Chỉ `docker compose down -v` mới xóa dữ liệu. Bảng được tự migrate khi khởi động.

## Biến môi trường

Khai báo trong file `.env`:

| Biến | Bắt buộc | Mặc định | Ý nghĩa |
|---|---|---|---|
| `JWT_SECRET` | Có | — | Khóa ký JWT. Dùng chuỗi ngẫu nhiên dài, giữ bí mật |
| `PORT` | Không | `5150` | Cổng mở ra máy chủ |
| `HOST` | Không | `http://localhost:5150` | URL công khai, dùng để tạo link trong mail |
| `MAILER_HOST` | Không | `localhost` | SMTP server |
| `MAILER_PORT` | Không | `587` | Cổng SMTP |
| `MAILER_USER` | Không | `unset` | Tài khoản SMTP |
| `MAILER_PASSWORD` | Không | `unset` | Mật khẩu SMTP |

Ví dụ đổi cổng sang 8080:

```sh
PORT=8080
HOST=http://localhost:8080
```

Lưu ý: ở `production`, cấu hình bắt buộc mọi biến mailer phải có giá trị (không được rỗng), nên `MAILER_USER` và `MAILER_PASSWORD` có giá trị giữ chỗ `unset`. Muốn gửi mail thật, hãy đặt thông tin SMTP thật.

`.env` chứa khóa bí mật, **không commit** lên git.

## Xử lý sự cố

- **`required variable JWT_SECRET is missing a value`**: chưa tạo `.env`. Làm lại bước 2.
- **`Cannot connect to the Docker daemon`**: daemon Docker chưa chạy. Nếu dùng Kiri, bật Kiri lên rồi thử lại.
- **Cổng 5150 đã bị chiếm**: đặt `PORT` khác trong `.env`.
- **Container thoát ngay với lỗi `YAMLFile(... "config/production.yaml")`**: có biến mailer bị đặt thành rỗng. Xóa dòng đó trong `.env` hoặc cho giá trị khác rỗng.
- **Build lâu**: bình thường ở lần đầu, do phải biên dịch toàn bộ phụ thuộc Rust.
