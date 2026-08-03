# Menghubungkan Drove Cloud ke Google Drive

Panduan ini menyiapkan OAuth Google untuk Drove Cloud. Credential dan token disimpan lokal pada perangkat pengguna dan tidak boleh dimasukkan ke repository.

## 1. Buat Google Cloud Project

1. Buka [Google Cloud Console](https://console.cloud.google.com/).
2. Buat project baru atau pilih project yang akan dipakai khusus untuk Drove Cloud.
3. Pastikan project yang sama tetap aktif pada semua langkah berikutnya.

## 2. Aktifkan Google Drive API

1. Buka **APIs & Services → Library**.
2. Cari **Google Drive API**.
3. Pilih API tersebut lalu klik **Enable**.

Tanpa langkah ini, operasi daftar file, upload, dan restore akan mendapat respons `403 Forbidden`.

## 3. Konfigurasi OAuth consent screen

1. Buka **Google Auth Platform → Branding/Audience**.
2. Isi nama aplikasi dan email dukungan.
3. Jika aplikasi masih berstatus **Testing**, tambahkan akun Google yang digunakan sebagai **Test user**.
4. Pastikan scope berikut dapat diminta oleh aplikasi:

```text
https://www.googleapis.com/auth/drive.file
https://www.googleapis.com/auth/userinfo.email
```

Scope `drive.file` membatasi Drove Cloud pada file yang dibuat atau dibuka melalui aplikasi.

## 4. Buat OAuth Client

1. Buka **APIs & Services → Credentials**.
2. Pilih **Create credentials → OAuth client ID**.
3. Gunakan application type **Desktop app**.
4. Unduh credential JSON.
5. Salin nilai `client_id` dan `client_secret` ke **Settings → Akun Google** dalam Drove Cloud.

Loopback callback menggunakan alamat `127.0.0.1` dengan port dinamis. Desktop client tidak memerlukan redirect URI manual.

## 5. Login dan pilih folder

1. Tekan **Hubungkan Google Drive**.
2. Login melalui browser dan setujui akses Google Drive.
3. Kembali ke aplikasi lalu pilih folder lokal yang akan dipantau.
4. Aktifkan sinkronisasi otomatis atau jalankan **Sinkronkan sekarang**.

Jika muncul `ACCESS_TOKEN_SCOPE_INSUFFICIENT`, putuskan akun dari Drove Cloud kemudian hubungkan ulang agar Google menerbitkan token dengan scope terbaru.

## Model penyimpanan dan restore

- Daftar pada Drove Cloud berasal dari metadata Google Drive seperti nama, ukuran, tipe, dan waktu perubahan.
- Isi file tidak diunduh saat daftar dibuka.
- Gunakan tombol **Restore ke lokal** pada file untuk memilih lokasi unduhan.
- Google Docs, Sheets, dan Slides diekspor masing-masing menjadi DOCX, XLSX, dan PPTX ketika direstore.
- Sinkronisasi bersifat satu arah dari folder lokal menuju folder `Drove Cloud` di Google Drive. File sumber lokal tidak dihapus oleh aplikasi.

## Bebaskan ruang lokal

Fitur ini tersedia di **Settings → Bebaskan ruang lokal** dan tidak berjalan otomatis. Sebelum menghapus file lokal, Drove Cloud memastikan bahwa:

1. file memiliki catatan upload yang berhasil;
2. ukuran dan waktu modifikasi lokal belum berubah sejak upload;
3. file Drive masih tersedia, tidak berada di sampah, dan ukurannya sama.

File yang tidak memenuhi seluruh pemeriksaan akan dilewati. Setelah dibersihkan, metadata tetap terlihat dalam cloud file manager dan file dapat dikembalikan dengan tombol **Restore ke lokal**.

Fitur ini tidak membuat placeholder filesystem transparan. Program lain akan melihat bahwa file tersebut tidak ada di disk sampai dilakukan restore.

## Keamanan

- Jangan commit Client ID pribadi, Client Secret, access token, atau refresh token.
- Jangan membagikan file credential JSON.
- Putuskan akun dari aplikasi jika perangkat akan dipindahtangankan.
