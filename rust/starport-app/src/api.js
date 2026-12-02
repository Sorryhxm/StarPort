// window.api for the unchanged StarPort UI (ADR-001): the same members as preload.js, over Tauri IPC.
(() => {
  if (window.api || !window.__TAURI_INTERNALS__ || location.hostname !== 'tauri.localhost') return;
  const ipc = window.__TAURI_INTERNALS__;
  // Electron rejected with an Error; keep `.message` for the UI's error handling.
  const call = (cmd, args) => ipc.invoke(cmd, args).catch((e) => { throw new Error(String(e?.message ?? e)); });
  const on = (event) => (cb) => ipc.invoke('plugin:event|listen', {
    event, target: { kind: 'Any' }, handler: ipc.transformCallback((e) => cb(e.payload)),
  });
  window.api = Object.freeze({
    platform: 'win32',
    status: () => call('status'),
    encoders: () => call('encoders'),
    installYtdlp: (language) => call('install_ytdlp', { language }),
    installFfmpeg: (language) => call('install_ffmpeg', { language }),
    updateYtdlp: (language) => call('update_ytdlp', { language }),
    youtubeSignIn: (language) => call('youtube_sign_in', { language }),
    youtubeSignOut: (language) => call('youtube_sign_out', { language }),
    pickFolder: () => call('pick_folder'),
    openFolder: (dir) => call('open_folder', { dir }),
    showFile: (file) => call('show_file', { file }),
    setTheme: (theme) => call('set_theme', { theme }),
    download: (options) => call('download', { options }),
    preview: (options) => call('preview', { options }),
    notify: (options) => call('notify', { options }),
    cancel: () => call('cancel'),
    onProgress: on('progress'),
    onInstallProgress: on('install-progress'),
    onLog: on('log'),
    appUpdateState: () => call('app_update_state'),
    installAppUpdate: () => call('install_app_update'),
    onAppUpdate: on('app-update'),
  });
})();
