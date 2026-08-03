<p align="center">
  <img src="public/drove-icon.png" width="112" alt="Drove Cloud logo" />
</p>

<h1 align="center">Drove Cloud</h1>

<p align="center">
  Cloud file manager desktop untuk Linux dengan sinkronisasi otomatis ke Google Drive.
</p>

<p align="center">
  <strong>Tauri 2</strong> · <strong>Rust</strong> · <strong>Vue 3</strong> · <strong>Google Drive API</strong>
</p>

## Tentang Drove Cloud

Drove Cloud adalah aplikasi desktop open-source untuk mencadangkan folder Linux ke Google Drive dan mengelola file cloud dari satu antarmuka. Aplikasi memantau perubahan pada folder pilihan, mempertahankan struktur subfolder, dan mengunggah file baru atau yang berubah ke folder `Drove Cloud`.

```text
Folder lokal Linux → Drove Cloud → Google Drive
```

Daftar file di aplikasi berasal dari metadata Google Drive. Isi file cloud hanya diunduh ketika pengguna memilih **Restore ke lokal**.

## Fitur

- Google OAuth Desktop dengan PKCE dan callback loopback `127.0.0.1`.
- Cloud file manager dengan navigasi folder, breadcrumb, pencarian, sorting, serta tampilan list/grid.
- Sinkronisasi manual dan otomatis dengan interval yang dapat diatur.
- Struktur subfolder lokal dipertahankan sebagai folder Google Drive.
- Progress sinkronisasi: file aktif, urutan file, total file, dan persentase.
- Informasi kapasitas dan penggunaan storage Google Drive.
- Restore file Drive ke lokasi lokal pilihan.
- Ekspor Google Docs, Sheets, dan Slides menjadi DOCX, XLSX, dan PPTX saat restore.
- Rename file dan folder langsung dari cloud file manager.
- **Bebaskan ruang lokal** untuk menghapus salinan lokal yang sudah diverifikasi aman di Drive.
- Riwayat aktivitas upload, restore, dan error.
- Paket production Linux `.deb` dan `.AppImage`.

## Keamanan fitur “Bebaskan ruang lokal”

Pembersihan lokal bersifat manual, terpisah dari proses upload, dan selalu membutuhkan konfirmasi. Sebelum menghapus file, Drove Cloud memastikan:

1. file memiliki catatan upload yang berhasil;
2. ukuran serta waktu modifikasi lokal belum berubah sejak upload;
3. file remote masih tersedia dan tidak berada di sampah;
4. ukuran file lokal sama dengan ukuran file Google Drive.

File yang gagal pada salah satu pemeriksaan akan dilewati. Setelah dibersihkan, metadata tetap terlihat di aplikasi dan file dapat dikembalikan menggunakan **Restore ke lokal**.

> Fitur ini bukan placeholder filesystem transparan seperti FUSE atau OneDrive Files On-Demand. Setelah dibersihkan, file benar-benar tidak berada di disk sampai dilakukan restore.

## Persyaratan

- Linux x86_64. Pengembangan utama dilakukan pada Ubuntu.
- Node.js 20 atau lebih baru.
- Rust stable.
- Project Google Cloud dengan Google Drive API aktif.
- OAuth Client bertipe **Desktop app**.

Dependensi build Ubuntu:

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

## Konfigurasi Google Drive

1. Buat atau pilih project di [Google Cloud Console](https://console.cloud.google.com/).
2. Aktifkan **Google Drive API**.
3. Konfigurasikan **OAuth consent screen**.
4. Tambahkan akun sebagai **Test user** jika aplikasi masih berstatus Testing.
5. Buat OAuth Client ID dengan application type **Desktop app**.
6. Unduh credential JSON.
7. Masukkan `client_id` dan `client_secret` melalui Settings Drove Cloud.

Scope yang digunakan:

```text
https://www.googleapis.com/auth/drive.file
https://www.googleapis.com/auth/userinfo.email
```

Scope `drive.file` membatasi akses aplikasi pada file yang dibuat atau dibuka melalui Drove Cloud. Panduan lebih lengkap tersedia di [docs/GOOGLE_DRIVE_SETUP.md](docs/GOOGLE_DRIVE_SETUP.md).

## Menjalankan dari source

```bash
git clone https://github.com/yogaananda6677/drove-cloud.git
cd drove-cloud
npm install
npm run tauri dev
```

## Build production

Build seluruh bundle Linux:

```bash
npm run tauri build
```

Build `.deb` saja:

```bash
npm run tauri build -- --bundles deb
```

Hasil build berada di:

```text
src-tauri/target/release/bundle/deb/
src-tauri/target/release/bundle/appimage/
```

Instal paket `.deb`:

```bash
sudo apt install "./src-tauri/target/release/bundle/deb/Drove Cloud_VERSION_amd64.deb"
```

## Arsitektur singkat

```text
Vue UI
  │ Tauri commands & events
  ▼
Rust backend
  ├── OAuth 2.0 + PKCE
  ├── scanner dan sync worker
  ├── indeks sinkronisasi lokal
  ├── Google Drive upload/list/export
  └── verifikasi cleanup lokal
         │
         ▼
   Google Drive API
```

File penting:

```text
src/App.vue                         Cloud file manager UI
src/style.css                       Desktop visual system
src-tauri/src/lib.rs                OAuth, Drive API, sync, restore, cleanup
src-tauri/tauri.conf.json           Konfigurasi build dan bundle
docs/GOOGLE_DRIVE_SETUP.md          Panduan koneksi Google Drive
```

## Data lokal dan privasi

Data runtime biasanya tersimpan di:

```text
~/.local/share/id.drovecloud.desktop/
```

Direktori tersebut berisi konfigurasi, indeks sinkronisasi, serta token OAuth. Data runtime, credential pengguna, `node_modules`, dan hasil build tidak dimasukkan ke repository.

> Implementasi saat ini menyimpan token dan Client Secret sebagai JSON lokal milik pengguna. Untuk lingkungan dengan kebutuhan keamanan tinggi, integrasi Linux Secret Service/keyring masih direkomendasikan.

## Batasan saat ini

- Sinkronisasi utama bersifat satu arah dari folder lokal menuju Google Drive.
- Menghapus file lokal tidak menghapus file Drive.
- Rename pada Drive dapat kembali mengikuti nama lokal ketika file sumber diubah dan di-upload ulang.
- Progress upload dihitung berdasarkan jumlah file, belum berdasarkan byte jaringan per file.
- File dibaca penuh ke memori ketika upload; chunk streaming untuk file sangat besar belum tersedia.
- Belum tersedia tray icon, autostart, conflict resolution dua arah, atau placeholder filesystem transparan.

## Kontribusi

Kontribusi sangat terbuka.

1. Fork repository ini.
2. Buat branch fitur: `git checkout -b feature/nama-fitur`.
3. Jalankan pemeriksaan sebelum commit:

   ```bash
   npm run build
   cd src-tauri && cargo check
   ```

4. Commit perubahan dan buka pull request dengan penjelasan tujuan serta cara pengujian.

Jangan memasukkan OAuth Client Secret, access token, refresh token, file credential JSON, atau data pribadi ke issue maupun pull request.

## Lisensi

Drove Cloud dirilis sebagai perangkat lunak open-source di bawah [MIT License](LICENSE).
