# Drove Cloud

Aplikasi desktop Linux berbasis **Tauri 2 + Vue 3 + Rust** untuk melakukan backup satu arah:

```text
Folder Linux → Google Drive/Drove Cloud
```

Drove Cloud mengunggah file baru dan memperbarui file yang berubah. Aplikasi tidak menghapus file lokal dan pada versi awal tidak mengunduh perubahan dari Drive.

## Fitur MVP

- Login Google OAuth Desktop melalui browser
- PKCE dan callback loopback `127.0.0.1`
- Pilih folder lokal Linux
- Membuat folder `Drove Cloud` otomatis di Google Drive
- Scan rekursif seluruh subfolder
- Upload baru dan update file yang berubah
- Resumable upload Google Drive
- Sinkronisasi manual dan otomatis setiap 30 detik
- Menyimpan indeks sinkronisasi lokal
- Build Linux `.deb` dan `.AppImage`

> Catatan MVP: struktur subfolder lokal dipertahankan sebagai bagian dari nama file Drive, misalnya `Kuliah/tugas.pdf`. Folder Drive bertingkat dapat ditambahkan pada versi berikutnya.

## 1. Persiapan Ubuntu

```bash
sudo apt update
sudo apt install -y \
  libwebkit2gtk-4.1-dev \
  build-essential \
  curl \
  wget \
  file \
  libxdo-dev \
  libssl-dev \
  libayatana-appindicator3-dev \
  librsvg2-dev
```

Install Node.js dan Rust bila belum ada:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
node --version
rustc --version
```

Disarankan Node.js 20+.

## 2. Membuat OAuth Client ID Google

1. Buka Google Cloud Console.
2. Buat atau pilih project.
3. Aktifkan **Google Drive API**.
4. Konfigurasi **OAuth consent screen**.
5. Tambahkan emailmu sebagai **Test user** jika aplikasi masih Testing.
6. Buka **Credentials → Create credentials → OAuth client ID**.
7. Pilih application type **Desktop app**.
8. Unduh file JSON credential, lalu salin `client_id` dan `client_secret` ke Drove Cloud.

Tidak perlu menambahkan redirect URI secara manual untuk tipe Desktop App. Drove Cloud menggunakan callback loopback lokal dengan port dinamis.

Scope aplikasi:

```text
https://www.googleapis.com/auth/drive.file
https://www.googleapis.com/auth/userinfo.email
```

`drive.file` membatasi akses ke file dan folder yang dibuat/dibuka oleh Drove Cloud.

## 3. Menjalankan

```bash
cd drove-cloud
npm install
npm run tauri dev
```

Di aplikasi:

1. Tempel OAuth Client ID dan Client Secret dari credential Desktop app.
2. Klik **Hubungkan akun**.
3. Login di browser.
4. Pilih folder lokal.
5. Klik **Sinkronkan sekarang** atau aktifkan sinkronisasi otomatis.

## 4. Build Linux

```bash
npm run tauri build
```

Hasil build biasanya berada di:

```text
src-tauri/target/release/bundle/deb/
src-tauri/target/release/bundle/appimage/
```

## Penyimpanan data lokal

Konfigurasi, token, dan indeks disimpan di direktori data aplikasi Linux, biasanya:

```text
~/.local/share/id.drovecloud.desktop/
```

Untuk versi produksi publik, token sebaiknya dipindahkan ke Linux Secret Service/keyring. Versi MVP menyimpannya sebagai JSON lokal dengan permission direktori milik pengguna.

## Batasan versi awal

- Sinkronisasi satu arah saja: Linux ke Drive.
- Tidak menghapus file Drive ketika file lokal dihapus.
- Perubahan nama file lokal akan dianggap file baru.
- File dibaca penuh ke memori ketika upload; untuk file sangat besar, worker chunk streaming perlu ditambahkan.
- Subfolder lokal belum dibuat sebagai folder bertingkat di Drive.
- Belum ada tray icon dan autostart saat login Linux.

## Struktur penting

```text
src/App.vue               UI Vue
src-tauri/src/lib.rs      OAuth, Drive API, scanner, worker
src-tauri/tauri.conf.json konfigurasi desktop/build
```
