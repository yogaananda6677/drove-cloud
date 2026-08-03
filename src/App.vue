<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";

type AppConfig = {
  local_folder: string | null;
  drive_folder_id: string | null;
  drive_folder_name: string;
  google_client_id: string;
  google_client_secret: string;
  auto_sync: boolean;
  sync_interval_seconds: number;
};
type AppStatus = { connected: boolean; email: string | null; config: AppConfig; worker_running: boolean };
type DriveItem = { id: string; name: string; mimeType: string; size: string | null; modifiedTime: string | null; webViewLink: string | null };
type DriveOverview = { storageLimit: string | null; storageUsage: string; driveUsage: string; trashUsage: string; files: DriveItem[] };
type SyncEvent = { kind: "scan_started" | "uploading" | "uploaded" | "skipped" | "failed" | "finished" | "progress"; path?: string; message: string; current?: number; total?: number; percent?: number };
type Crumb = { id: string | null; name: string };
type CleanupReport = { removedFiles: number; skippedFiles: number; freedBytes: number };

const status = ref<AppStatus | null>(null);
const drive = ref<DriveOverview | null>(null);
const activity = ref<SyncEvent[]>([]);
const clientId = ref("");
const clientSecret = ref("");
const busy = ref(false);
const driveLoading = ref(false);
const error = ref("");
const driveError = ref("");
const settingsOpen = ref(false);
const activityOpen = ref(false);
const helpOpen = ref(false);
const restoringId = ref<string | null>(null);
const syncProgress = ref<SyncEvent | null>(null);
const renameTarget = ref<DriveItem | null>(null);
const renameName = ref("");
const cleanupOpen = ref(false);
const cleanupBusy = ref(false);
const cleanupResult = ref<CleanupReport | null>(null);
const viewMode = ref<"list" | "grid">("list");
const search = ref("");
const sortBy = ref<"name" | "modified" | "size">("name");
const crumbs = ref<Crumb[]>([{ id: null, name: "Drove Cloud" }]);
let unlisten: UnlistenFn | undefined;

const currentCrumb = computed(() => crumbs.value[crumbs.value.length - 1]);
const currentFolderId = computed(() => currentCrumb.value?.id || null);
const displayedFiles = computed(() => {
  const query = search.value.trim().toLocaleLowerCase("id-ID");
  const result = [...(drive.value?.files || [])].filter(file => !query || file.name.toLocaleLowerCase("id-ID").includes(query));
  return result.sort((a, b) => {
    const folders = Number(isFolder(b)) - Number(isFolder(a));
    if (folders) return folders;
    if (sortBy.value === "modified") return (b.modifiedTime || "").localeCompare(a.modifiedTime || "");
    if (sortBy.value === "size") return Number(b.size || 0) - Number(a.size || 0);
    return a.name.localeCompare(b.name, "id-ID", { numeric: true });
  });
});
const storagePercent = computed(() => drive.value?.storageLimit ? Math.min(100, Number(drive.value.storageUsage) / Number(drive.value.storageLimit) * 100) : 0);
const syncLabel = computed(() => busy.value ? "Menyinkronkan…" : status.value?.worker_running ? "Sinkronisasi aktif" : "Sinkronisasi dijeda");

function isFolder(file: DriveItem) { return file.mimeType === "application/vnd.google-apps.folder"; }
function formatBytes(value: string | null | undefined) {
  if (!value) return "—";
  let size = Number(value);
  if (!Number.isFinite(size)) return "—";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) { size /= 1024; unit++; }
  return `${size.toLocaleString("id-ID", { maximumFractionDigits: unit ? 1 : 0 })} ${units[unit]}`;
}
function formatDate(value: string | null) {
  return value ? new Intl.DateTimeFormat("id-ID", { day: "2-digit", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit" }).format(new Date(value)) : "—";
}
function fileMark(file: DriveItem) {
  if (isFolder(file)) return "folder";
  const ext = file.name.split(".").pop()?.toLowerCase();
  if (["png", "jpg", "jpeg", "gif", "webp", "svg"].includes(ext || "")) return "image";
  if (["doc", "docx", "odt", "pdf"].includes(ext || "")) return "document";
  if (["xls", "xlsx", "csv"].includes(ext || "")) return "sheet";
  if (["mp4", "mov", "mkv", "mp3", "wav"].includes(ext || "")) return "media";
  return "file";
}

async function refreshStatus() {
  status.value = await invoke<AppStatus>("get_status");
  clientId.value = status.value.config.google_client_id;
  clientSecret.value = status.value.config.google_client_secret;
}
async function refreshDrive() {
  if (!status.value?.connected) { drive.value = null; return; }
  driveLoading.value = true;
  driveError.value = "";
  try {
    drive.value = await invoke<DriveOverview>("get_drive_overview", { folderId: currentFolderId.value });
  } catch (e) { driveError.value = String(e); }
  finally { driveLoading.value = false; }
}
async function saveSettings() {
  if (!status.value) return;
  error.value = "";
  await invoke("save_config", { config: { ...status.value.config, google_client_id: clientId.value.trim(), google_client_secret: clientSecret.value.trim() } });
  await refreshStatus();
}
async function connectGoogle() {
  if (!clientId.value.trim()) { error.value = "Masukkan OAuth Client ID terlebih dahulu."; return; }
  busy.value = true; error.value = "";
  try { await saveSettings(); await invoke("google_login"); await refreshStatus(); settingsOpen.value = false; await refreshDrive(); }
  catch (e) { error.value = String(e); }
  finally { busy.value = false; }
}
async function disconnectGoogle() {
  if (status.value?.worker_running) await invoke("stop_sync_worker");
  await invoke("google_logout");
  await refreshStatus(); drive.value = null; crumbs.value = [{ id: null, name: "Drove Cloud" }];
}
async function chooseFolder() {
  const selected = await open({ directory: true, multiple: false, title: "Pilih folder yang disinkronkan" });
  if (typeof selected === "string" && status.value) { status.value.config.local_folder = selected; await saveSettings(); }
}
async function toggleAutoSync() {
  if (!status.value) return;
  status.value.config.auto_sync = !status.value.config.auto_sync;
  await saveSettings();
  await invoke(status.value.config.auto_sync ? "start_sync_worker" : "stop_sync_worker");
  await refreshStatus();
}
async function syncNow() {
  busy.value = true; error.value = "";
  activity.value.unshift({ kind: "scan_started", message: "Memulai sinkronisasi manual…" });
  try { await saveSettings(); await invoke("sync_now"); await refreshDrive(); }
  catch (e) { error.value = String(e); activity.value.unshift({ kind: "failed", message: String(e) }); }
  finally { busy.value = false; await refreshStatus(); }
}
async function openItem(file: DriveItem) {
  if (isFolder(file)) { crumbs.value.push({ id: file.id, name: file.name }); search.value = ""; await refreshDrive(); }
  else if (file.webViewLink) window.open(file.webViewLink, "_blank");
}
function restoreFileName(file: DriveItem) {
  const extensions: Record<string, string> = {
    "application/vnd.google-apps.document": ".docx",
    "application/vnd.google-apps.spreadsheet": ".xlsx",
    "application/vnd.google-apps.presentation": ".pptx",
    "application/vnd.google-apps.drawing": ".png",
  };
  const extension = extensions[file.mimeType] || "";
  return extension && !file.name.toLowerCase().endsWith(extension) ? `${file.name}${extension}` : file.name;
}
async function restoreFile(file: DriveItem) {
  if (isFolder(file)) return;
  const base = status.value?.config.local_folder;
  const destination = await save({ title: `Restore ${file.name}`, defaultPath: base ? `${base}/${restoreFileName(file)}` : restoreFileName(file) });
  if (!destination) return;
  restoringId.value = file.id;
  error.value = "";
  try {
    await invoke("restore_drive_file", { fileId: file.id, mimeType: file.mimeType, destinationPath: destination });
    activity.value.unshift({ kind: "uploaded", path: destination, message: `Restore berhasil: ${file.name}` });
  } catch (e) {
    error.value = String(e);
    activity.value.unshift({ kind: "failed", path: file.name, message: `Restore gagal: ${String(e)}` });
  } finally { restoringId.value = null; }
}
function startRename(file: DriveItem) { renameTarget.value = file; renameName.value = file.name; }
async function submitRename() {
  if (!renameTarget.value || !renameName.value.trim()) return;
  const target = renameTarget.value;
  try {
    await invoke("rename_drive_item", { fileId: target.id, newName: renameName.value.trim() });
    activity.value.unshift({ kind: "uploaded", path: renameName.value.trim(), message: `${isFolder(target) ? 'Folder' : 'File'} berhasil diganti nama` });
    renameTarget.value = null;
    await refreshDrive();
  } catch (e) { error.value = String(e); }
}
async function cleanLocalSpace() {
  cleanupBusy.value = true; cleanupResult.value = null; error.value = "";
  try {
    cleanupResult.value = await invoke<CleanupReport>("clean_local_files");
    activity.value.unshift({ kind: "finished", message: `${cleanupResult.value.removedFiles} file lokal dibersihkan (${formatBytes(String(cleanupResult.value.freedBytes))})` });
  } catch (e) { error.value = String(e); }
  finally { cleanupBusy.value = false; }
}
async function goToCrumb(index: number) { crumbs.value = crumbs.value.slice(0, index + 1); await refreshDrive(); }

onMounted(async () => {
  await refreshStatus();
  settingsOpen.value = !status.value?.connected || !status.value?.config.local_folder;
  await refreshDrive();
  unlisten = await listen<SyncEvent>("sync-event", ({ payload }) => {
    if (payload.kind === "progress") syncProgress.value = payload;
    else { activity.value.unshift(payload); activity.value = activity.value.slice(0, 100); }
    if (payload.kind === "finished") {
      refreshDrive();
      window.setTimeout(() => { syncProgress.value = null; }, 900);
    }
  });
});
onUnmounted(() => unlisten?.());
</script>

<template>
  <div class="app-shell">
    <header class="appbar">
      <div class="app-brand"><img class="brand-logo" src="/drove-logo.png" alt="Drove Cloud" /><strong>Drove</strong><em>Cloud</em></div>
      <div class="global-search"><span>⌕</span><input v-model="search" placeholder="Cari file di Drove Cloud" /></div>
      <div class="app-actions">
        <button class="icon-button" title="Panduan koneksi" @click="helpOpen = true">?</button>
        <button class="icon-button" title="Aktivitas" @click="activityOpen = !activityOpen"><span>↕</span><i v-if="activity.length"></i></button>
        <button class="icon-button" title="Pengaturan" @click="settingsOpen = true">⚙</button>
        <button class="profile" @click="settingsOpen = true"><span>{{ status?.email?.slice(0, 1).toUpperCase() || '?' }}</span><div><b>{{ status?.email || 'Belum terhubung' }}</b><small>{{ syncLabel }}</small></div></button>
      </div>
    </header>

    <aside class="sidebar">
      <button class="sync-primary" :disabled="busy || !status?.connected || !status?.config.local_folder" @click="syncNow"><span>↥</span>{{ busy ? 'Menyinkronkan…' : 'Sinkronkan sekarang' }}</button>
      <nav>
        <button class="active"><span>▱</span>File saya</button>
        <button @click="activityOpen = true"><span>◷</span>Aktivitas <i v-if="activity.length">{{ activity.length }}</i></button>
        <button @click="settingsOpen = true"><span>⚙</span>Pengaturan</button>
      </nav>
      <div class="sync-source">
        <div class="sidebar-title"><span>FOLDER TERSINKRON</span><button @click="settingsOpen = true">＋</button></div>
        <button class="source-folder" @click="settingsOpen = true"><span>◆</span><div><b>{{ status?.config.drive_folder_name || 'Drove Cloud' }}</b><small>{{ status?.config.local_folder || 'Folder lokal belum dipilih' }}</small></div><i :class="{ online: status?.worker_running }"></i></button>
      </div>
      <div class="storage-card" v-if="drive">
        <div><span>Penyimpanan</span><b>{{ Math.round(storagePercent) }}%</b></div>
        <div class="storage-track"><i :style="{ width: `${storagePercent}%` }"></i></div>
        <p><strong>{{ formatBytes(drive.storageUsage) }}</strong> dari {{ drive.storageLimit ? formatBytes(drive.storageLimit) : 'tak terbatas' }}</p>
      </div>
      <div class="sidebar-status"><i :class="{ online: status?.worker_running }"></i><div><b>{{ syncLabel }}</b><small>{{ status?.config.auto_sync ? `Memeriksa setiap ${status.config.sync_interval_seconds} detik` : 'Aktifkan dari pengaturan' }}</small></div></div>
    </aside>

    <main class="workspace">
      <div class="workspace-heading">
        <div class="breadcrumbs"><button v-for="(crumb, index) in crumbs" :key="`${crumb.id}-${index}`" :class="{ current: index === crumbs.length - 1 }" @click="goToCrumb(index)">{{ crumb.name }}<span v-if="index < crumbs.length - 1">›</span></button></div>
        <div class="view-actions">
          <select v-model="sortBy"><option value="name">Nama</option><option value="modified">Terakhir diubah</option><option value="size">Ukuran</option></select>
          <div class="segmented"><button :class="{ active: viewMode === 'list' }" @click="viewMode = 'list'">☷</button><button :class="{ active: viewMode === 'grid' }" @click="viewMode = 'grid'">▦</button></div>
          <button class="refresh-button" :disabled="driveLoading" @click="refreshDrive">↻</button>
        </div>
      </div>

      <div v-if="error || driveError" class="error-banner"><span>!</span><p>{{ error || driveError }}</p><button @click="error = ''; driveError = ''">×</button></div>
      <div class="folder-summary"><div><h1>{{ currentCrumb?.name }}</h1><p>{{ displayedFiles.length }} item · {{ syncLabel }}</p></div><span v-if="driveLoading" class="loading-label"><i></i>Memuat Drive</span></div>

      <section v-if="!status?.connected" class="welcome-state"><span class="welcome-icon">☁</span><h2>Hubungkan Google Drive</h2><p>Masukkan credential Google untuk mulai mengelola dan menyinkronkan file cloud.</p><button @click="settingsOpen = true">Buka pengaturan</button></section>
      <section v-else-if="!driveLoading && displayedFiles.length === 0" class="welcome-state"><span class="welcome-icon">▱</span><h2>{{ search ? 'File tidak ditemukan' : 'Folder ini masih kosong' }}</h2><p>{{ search ? 'Coba kata kunci lain.' : 'Pilih folder lokal dan sinkronkan untuk mengunggah file pertamamu.' }}</p><button v-if="!search" :disabled="!status?.config.local_folder" @click="syncNow">Sinkronkan folder</button></section>

      <section v-else-if="viewMode === 'list'" class="file-list">
        <div class="file-head"><span>Nama</span><span>Ukuran</span><span>Terakhir diubah</span><span></span></div>
        <div v-for="file in displayedFiles" :key="file.id" class="file-row" @dblclick="openItem(file)">
          <span class="file-name"><i :class="['file-icon', fileMark(file)]">{{ isFolder(file) ? '▰' : '▤' }}</i><span><b>{{ file.name }}</b><small>{{ isFolder(file) ? 'Folder Google Drive' : file.mimeType }}</small></span></span>
          <span>{{ isFolder(file) ? '—' : formatBytes(file.size) }}</span><span>{{ formatDate(file.modifiedTime) }}</span>
          <span class="row-actions"><button title="Ganti nama" @click.stop="startRename(file)">✎</button><button v-if="!isFolder(file)" title="Restore ke lokal" :disabled="restoringId === file.id" @click.stop="restoreFile(file)">{{ restoringId === file.id ? '…' : '↓' }}</button><button title="Buka" @click.stop="openItem(file)">›</button></span>
        </div>
      </section>

      <section v-else class="file-grid">
        <div v-for="file in displayedFiles" :key="file.id" class="file-tile" @dblclick="openItem(file)">
          <span :class="['tile-icon', fileMark(file)]">{{ isFolder(file) ? '▰' : '▤' }}</span><b>{{ file.name }}</b><small>{{ isFolder(file) ? 'Folder' : formatBytes(file.size) }}</small>
          <div class="tile-actions"><button title="Ganti nama" @click.stop="startRename(file)">✎</button><button v-if="!isFolder(file)" title="Restore ke lokal" :disabled="restoringId === file.id" @click.stop="restoreFile(file)">↓</button><button title="Buka" @click.stop="openItem(file)">›</button></div>
        </div>
      </section>
    </main>

    <div v-if="syncProgress" class="sync-progress-panel">
      <div class="progress-copy"><span class="progress-cloud">↥</span><div><b>{{ syncProgress.message }}</b><small>{{ syncProgress.path || 'Menyiapkan sinkronisasi' }}</small></div><strong>{{ syncProgress.percent || 0 }}%</strong></div>
      <div class="progress-track"><i :style="{ width: `${syncProgress.percent || 0}%` }"></i></div>
      <p>File {{ syncProgress.current || 0 }} dari {{ syncProgress.total || 0 }}</p>
    </div>

    <aside v-if="activityOpen" class="activity-drawer">
      <div class="drawer-head"><div><small>RIWAYAT</small><h2>Aktivitas sinkronisasi</h2></div><button @click="activityOpen = false">×</button></div>
      <button class="clear-log" @click="activity = []">Bersihkan aktivitas</button>
      <div v-if="!activity.length" class="drawer-empty">Belum ada aktivitas.</div>
      <div class="event-list"><div v-for="(item, index) in activity" :key="index" :class="['event', item.kind]"><span>{{ item.kind === 'failed' ? '!' : item.kind === 'uploaded' ? '✓' : '↥' }}</span><div><b>{{ item.message }}</b><small>{{ item.path || 'Drove Cloud' }}</small></div></div></div>
    </aside>

    <div v-if="settingsOpen" class="modal-backdrop" @click.self="settingsOpen = false">
      <section class="settings-modal">
        <div class="modal-head"><div><small>PREFERENSI</small><h2>Pengaturan Drove Cloud</h2><p>Kelola akun, folder sumber, dan sinkronisasi otomatis.</p></div><button @click="settingsOpen = false">×</button></div>
        <div class="settings-section"><div class="settings-copy"><b>Akun Google</b><p>Credential OAuth Desktop untuk akses Google Drive.</p></div><div class="settings-fields"><label>OAuth Client ID<input v-model="clientId" :disabled="status?.connected" placeholder="…apps.googleusercontent.com" /></label><label>OAuth Client Secret<input v-model="clientSecret" :disabled="status?.connected" type="password" placeholder="GOCSPX-…" /></label><button v-if="!status?.connected" class="setting-action primary" :disabled="busy" @click="connectGoogle">Hubungkan Google Drive</button><button v-else class="setting-action danger" @click="disconnectGoogle">Putuskan {{ status.email }}</button></div></div>
        <div class="settings-section"><div class="settings-copy"><b>Folder lokal</b><p>Semua perubahan di folder ini akan dikirim ke cloud.</p></div><div class="settings-fields"><div class="selected-path"><span>▱</span><p>{{ status?.config.local_folder || 'Belum ada folder yang dipilih' }}</p></div><button class="setting-action" @click="chooseFolder">Pilih folder lain</button></div></div>
        <div class="settings-section"><div class="settings-copy"><b>Sinkronisasi otomatis</b><p>Pantau perubahan file tanpa menekan tombol sync.</p></div><div class="settings-fields inline"><button class="switch" :class="{ on: status?.config.auto_sync }" @click="toggleAutoSync"><span></span></button><label class="interval">Interval<input v-if="status" v-model.number="status.config.sync_interval_seconds" type="number" min="10" @change="saveSettings" /><em>detik</em></label></div></div>
        <div class="settings-section cleanup-setting"><div class="settings-copy"><b>Bebaskan ruang lokal</b><p>Hapus file lokal yang sudah diverifikasi aman di Google Drive. Metadata tetap tersedia dan file dapat direstore.</p></div><div class="settings-fields"><button class="setting-action warning" :disabled="!status?.connected" @click="cleanupOpen = true; cleanupResult = null">Periksa & bersihkan file lokal</button></div></div>
        <div class="settings-section"><div class="settings-copy"><b>Butuh bantuan?</b><p>Panduan lengkap konfigurasi Google Cloud dan OAuth.</p></div><div class="settings-fields"><button class="setting-action" @click="settingsOpen = false; helpOpen = true">Buka panduan koneksi</button></div></div>
        <p v-if="error" class="modal-error">{{ error }}</p>
        <div class="modal-footer"><button @click="settingsOpen = false">Selesai</button></div>
      </section>
    </div>

    <div v-if="helpOpen" class="modal-backdrop" @click.self="helpOpen = false">
      <section class="settings-modal guide-modal">
        <div class="modal-head"><div><small>PANDUAN KONEKSI</small><h2>Hubungkan Google Drive</h2><p>Siapkan Google Cloud sekali, lalu Drove Cloud akan menyimpan token login di perangkat.</p></div><button @click="helpOpen = false">×</button></div>
        <ol class="guide-steps">
          <li><span>1</span><div><b>Buat atau pilih Google Cloud Project</b><p>Buka Google Cloud Console dan gunakan satu project khusus untuk Drove Cloud.</p></div></li>
          <li><span>2</span><div><b>Aktifkan Google Drive API</b><p>Masuk ke APIs & Services → Library, cari Google Drive API, lalu klik Enable.</p></div></li>
          <li><span>3</span><div><b>Atur OAuth consent screen</b><p>Tambahkan email akunmu sebagai Test user jika status aplikasi masih Testing.</p></div></li>
          <li><span>4</span><div><b>Buat OAuth Client bertipe Desktop app</b><p>Unduh JSON credential dan salin nilai client_id serta client_secret ke Settings Drove Cloud.</p></div></li>
          <li><span>5</span><div><b>Hubungkan dan setujui akses</b><p>Login melalui browser dan izinkan scope drive.file. Jika scope berubah, putuskan akun lalu hubungkan ulang.</p></div></li>
        </ol>
        <div class="guide-note"><b>Privasi file</b><p>Drove Cloud hanya menampilkan metadata dari Google Drive. Isi file diunduh ke komputer hanya saat kamu memilih Restore.</p></div>
        <div class="modal-footer"><button @click="helpOpen = false; settingsOpen = true">Buka pengaturan</button></div>
      </section>
    </div>

    <div v-if="renameTarget" class="modal-backdrop" @click.self="renameTarget = null">
      <section class="confirm-modal">
        <small>GANTI NAMA DI DRIVE</small><h2>{{ renameTarget.name }}</h2><p>Masukkan nama baru untuk {{ isFolder(renameTarget) ? 'folder' : 'file' }} ini.</p>
        <input v-model="renameName" autofocus @keyup.enter="submitRename" />
        <div><button @click="renameTarget = null">Batal</button><button class="confirm-primary" :disabled="!renameName.trim()" @click="submitRename">Simpan nama</button></div>
      </section>
    </div>

    <div v-if="cleanupOpen" class="modal-backdrop" @click.self="!cleanupBusy && (cleanupOpen = false)">
      <section class="confirm-modal cleanup-modal">
        <span class="warning-mark">!</span><small>BEBASKAN RUANG LOKAL</small><h2>Hapus salinan lokal yang aman?</h2>
        <p>Drove Cloud hanya menghapus file yang ukuran dan waktu modifikasinya sama dengan upload terakhir serta masih terverifikasi ada di Google Drive. File berubah atau belum aman akan dilewati.</p>
        <div v-if="cleanupResult" class="cleanup-result"><b>{{ cleanupResult.removedFiles }} file dibersihkan</b><span>{{ formatBytes(String(cleanupResult.freedBytes)) }} dibebaskan · {{ cleanupResult.skippedFiles }} file dilewati</span></div>
        <div><button :disabled="cleanupBusy" @click="cleanupOpen = false">{{ cleanupResult ? 'Tutup' : 'Batal' }}</button><button v-if="!cleanupResult" class="confirm-danger" :disabled="cleanupBusy" @click="cleanLocalSpace">{{ cleanupBusy ? 'Memverifikasi file…' : 'Verifikasi & hapus lokal' }}</button></div>
      </section>
    </div>
  </div>
</template>
