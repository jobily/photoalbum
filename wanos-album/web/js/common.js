// Standalone WanOS Album - shared helpers extracted from WanOS desktop
const $ = s => document.querySelector(s);
function escapeHTML(text) {
  return String(text).replace(/[&<>\"]/g, ch => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '\"': "&quot;" }[ch]));
}
function escapeAttr(text) {
  return escapeHTML(text).replace(/'/g, "&#39;");
}
let floatingWindowZ = 2147483200;
let tunnelInfo = null;
let pendingSharePath = "";
let pendingShareCopyLinks = { lan: "", public: "", code: "", source: "" };

let pendingAppIconData = "", pendingAppEditIndex = -1, setupSubmitting = false, authSubmitting = false, memberAccounts = [], editingMemberId = "";

const minimizedWindows = new Map();

const api = (url, opt = {}) => fetch(url, { credentials: "same-origin", cache: "no-store", headers: { "Content-Type": "application/json", ...(opt.headers || {}) }, ...opt }).then(async r => {
  const t = await r.text();
  let j = {};
  try { j = t ? JSON.parse(t) : {}; } catch {}
  if (!r.ok) throw new Error(j.error || r.statusText);
  return j;
});

let floatingModalZ = floatingWindowZ;

function normalizeFloatingLayerZ() {
  const layers = Array.from(document.querySelectorAll(".window:not(.hidden),.dialog:not(.hidden),.viewer:not(.hidden),.auth-layer:not(.hidden),.album-lightbox:not(.hidden),.archive-dialog-layer:not(.hidden),.desktop-context-menu:not(.hidden),#startMenu:not(.hidden)"));
  layers.sort((a, b) => (Number(a.style.zIndex) || 0) - (Number(b.style.zIndex) || 0));
  let z = 2147483200;
  layers.forEach(layer => { layer.style.setProperty("z-index", String(++z), "important"); });
  floatingWindowZ = floatingModalZ = z;
}

function bringFloatingLayerToFront(el) {
  if (!el) return;
  if (floatingWindowZ > 2147483500 || floatingModalZ > 2147483500) normalizeFloatingLayerZ();
  const next = Math.max(floatingWindowZ || 0, floatingModalZ || 0, 2147483200) + 1;
  floatingWindowZ = floatingModalZ = next;
  el.style.setProperty("z-index", String(next), "important");
}

function bringWindowToFront(el) {
  bringFloatingLayerToFront(el);
}

function bringModalToFront(el) {
  bringFloatingLayerToFront(el);
}

function placeWindowAtCurrentPosition(el) {
  if (!el || el.dataset.floatingPlaced === "1") return;
  const rect = el.getBoundingClientRect();
  el.style.left = Math.max(8, rect.left) + "px";
  el.style.top = Math.max(8, rect.top) + "px";
  el.style.transform = "none";
  el.dataset.floatingPlaced = "1";
}

function getLooseWindowDragBounds(el) {
  const rect = el.getBoundingClientRect();
  const keepVisibleX = Math.min(Math.max(96, Math.round(rect.width * 0.22)), 180);
  const minLeft = Math.min(8, keepVisibleX - rect.width);
  const maxLeft = Math.max(8, window.innerWidth - keepVisibleX);
  const minTop = 0;
  const keepVisibleY = Math.min(Math.max(42, Math.round(rect.height * 0.12)), 72);
  const maxTop = Math.max(0, window.innerHeight - keepVisibleY);
  return { minLeft, maxLeft, minTop, maxTop };
}

function startWindowDrag(el, ev) {
  if (!el || ev.button !== 0 || isMobileLayout()) return;
  const blocked = ev.target.closest("button,input,textarea,select,label,a");
  if (blocked) return;
  placeWindowAtCurrentPosition(el);
  bringWindowToFront(el.closest(".window,.dialog,.viewer,.auth-layer,.album-lightbox") || el);
  const rect = el.getBoundingClientRect();
  el.classList.add("dragging");
  const startX = ev.clientX;
  const startY = ev.clientY;
  const startLeft = rect.left;
  const startTop = rect.top;
  let nextDx = 0, nextDy = 0, raf = 0, moved = false;
  const move = e => {
    nextDx = e.clientX - startX;
    nextDy = e.clientY - startY;
    if (!moved && Math.abs(nextDx) + Math.abs(nextDy) < 3) return;
    if (!moved) {
      moved = true;
      el.style.left = startLeft + "px";
      el.style.top = startTop + "px";
      el.style.transform = "translate3d(0,0,0)";
      document.body.classList.add("dragging-dialog");
    }
    if (raf) return;
    raf = requestAnimationFrame(() => {
      raf = 0;
      el.style.transform = "translate3d(" + nextDx + "px," + nextDy + "px,0)";
    });
  };
  const up = () => {
    if (raf) {
      cancelAnimationFrame(raf);
      raf = 0;
    }
    if (moved) {
      const bounds = getLooseWindowDragBounds(el);
      el.style.left = clamp(startLeft + nextDx, bounds.minLeft, bounds.maxLeft) + "px";
      el.style.top = clamp(startTop + nextDy, bounds.minTop, bounds.maxTop) + "px";
      el.style.transform = "none";
      document.body.classList.remove("dragging-dialog");
    }
    el.classList.remove("dragging");
    document.removeEventListener("pointermove", move);
    document.removeEventListener("pointerup", up);
  };
  document.addEventListener("pointermove", move);
  document.addEventListener("pointerup", up);
}

function ensureFloatingDialogInteractive(layer) {
  if (!layer) return;
  if (layer.dataset.frontReady !== "1") {
    layer.dataset.frontReady = "1";
    bringModalToFront(layer);
    layer.addEventListener("pointerdown", () => bringModalToFront(layer), true);
  }
  const box = layer.querySelector(".dialog-box, .viewer-box, .auth-box");
  if (!box || box.dataset.floatingInteractiveReady === "1") return;
  box.dataset.floatingInteractiveReady = "1";
  box.addEventListener("pointerdown", () => bringModalToFront(layer));
  const head = box.querySelector(".dialog-head, .viewer-head, .setup-head, .download-window-head");
  if (!head) return;
  if (head.classList.contains("download-window-head")) {
    head.addEventListener("pointerdown", ev => {
      bringModalToFront(layer);
      startWindowDrag(box, ev);
    });
    return;
  }
  const closeBtn = head.querySelector("button:not(.window-min-btn):not(.dialog-max-btn)");
  if (!head.querySelector(".dialog-max-btn")) {
    const maxBtn = document.createElement("button");
    maxBtn.type = "button";
    maxBtn.className = "dialog-max-btn";
    maxBtn.title = "放大";
    maxBtn.setAttribute("aria-label", "放大");
    maxBtn.textContent = "放大";
    maxBtn.style.marginLeft = closeBtn ? "0" : "auto";
    maxBtn.addEventListener("click", ev => {
      ev.stopPropagation();
      toggleDialogMaximize(box, maxBtn);
    });
    if (closeBtn) head.insertBefore(maxBtn, closeBtn);
    else head.appendChild(maxBtn);
  }
  head.addEventListener("pointerdown", ev => {
    bringModalToFront(layer);
    startWindowDrag(box, ev);
  });
}

function toggleDialogMaximize(box, btn) {
  if (!box) return;
  if (!box.classList.contains("maximized")) {
    box.dataset.restoreStyle = JSON.stringify({
      left: box.style.left || "",
      top: box.style.top || "",
      width: box.style.width || "",
      height: box.style.height || "",
      transform: box.style.transform || "",
      borderRadius: box.style.borderRadius || ""
    });
    box.classList.add("maximized");
    box.style.left = "0";
    box.style.top = "0";
    box.style.transform = "none";
    box.style.width = "100vw";
    box.style.height = window.matchMedia("(max-width:720px)").matches ? "calc(100dvh - 52px - env(safe-area-inset-bottom,0px))" : "calc(100vh - 48px)";
    box.style.borderRadius = "0";
    if (btn) {
      btn.textContent = "还原";
      btn.title = "还原";
      btn.setAttribute("aria-label", "还原");
      setWindowControlIcon(btn, "restore", "还原");
    }
    bringModalToFront(box.closest(".dialog, .auth-layer") || box);
    return;
  }
  const prev = box.dataset.restoreStyle ? JSON.parse(box.dataset.restoreStyle) : null;
  box.classList.remove("maximized");
  if (prev) {
    box.style.left = prev.left;
    box.style.top = prev.top;
    box.style.width = prev.width;
    box.style.height = prev.height;
    box.style.transform = prev.transform;
    box.style.borderRadius = prev.borderRadius;
  } else {
    box.style.left = "";
    box.style.top = "";
    box.style.width = "";
    box.style.height = "";
    box.style.transform = "";
    box.style.borderRadius = "";
  }
  delete box.dataset.restoreStyle;
  if (btn) {
    btn.textContent = "放大";
    btn.title = "放大";
    btn.setAttribute("aria-label", "放大");
    setWindowControlIcon(btn, "max", "放大");
  }
  bringModalToFront(box.closest(".dialog, .auth-layer") || box);
}

function ensureDialogResizable(layer) {
  const box = layer && layer.querySelector ? layer.querySelector(".dialog-box, .viewer-box, .auth-box") : null;
  if (!box || box.classList.contains("maximized") || box.dataset.resizableReady === "true") return;
  box.dataset.resizableReady = "true";
  const grip = document.createElement("div");
  grip.className = "dialog-resize-grip";
  grip.title = "拖动调整窗口大小";
  box.appendChild(grip);
  grip.addEventListener("pointerdown", e => startDialogResize(e, box));
}

function startDialogResize(e, box) {
  if (!box || box.classList.contains("maximized")) return;
  e.preventDefault();
  e.stopPropagation();
  try { e.currentTarget.setPointerCapture(e.pointerId); } catch (_) {}
  const setBoxStyle = (name, value, priority) => {
    if (!box || !box.style) return;
    box.style.setProperty(name, value, priority || "");
  };
  const forceImportant = box.classList.contains("viewer-box") || box.classList.contains("audio-preview");
  const rect = box.getBoundingClientRect();
  setBoxStyle("left", rect.left + "px");
  setBoxStyle("top", rect.top + "px");
  setBoxStyle("width", rect.width + "px", forceImportant ? "important" : "");
  setBoxStyle("height", rect.height + "px", forceImportant ? "important" : "");
  setBoxStyle("max-width", "none", forceImportant ? "important" : "");
  setBoxStyle("max-height", "none", forceImportant ? "important" : "");
  setBoxStyle("transform", "none");
  box.classList.add("resizing");
  document.body.classList.add("resizing-dialog");
  const startX = e.clientX, startY = e.clientY, startW = rect.width, startH = rect.height;
  const minW = Math.min(Math.max(Number(box.dataset.minWidth || 420), 320), window.innerWidth - 24);
  const minH = Math.min(Math.max(Number(box.dataset.minHeight || 260), 220), window.innerHeight - 24);
  const onMove = ev => {
    const maxW = Math.max(minW, window.innerWidth - rect.left - 12);
    const maxH = Math.max(minH, window.innerHeight - rect.top - 60);
    const nextW = Math.min(maxW, Math.max(minW, startW + ev.clientX - startX));
    const nextH = Math.min(maxH, Math.max(minH, startH + ev.clientY - startY));
    setBoxStyle("width", nextW + "px", forceImportant ? "important" : "");
    setBoxStyle("height", nextH + "px", forceImportant ? "important" : "");
  };
  const onUp = ev => {
    try { if (ev && e.currentTarget.hasPointerCapture(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId); } catch (_) {}
    document.removeEventListener("pointermove", onMove);
    document.removeEventListener("pointerup", onUp);
    document.removeEventListener("pointercancel", onUp);
    window.removeEventListener("blur", onUp);
    box.classList.remove("resizing");
    document.body.classList.remove("resizing-dialog");
  };
  document.addEventListener("pointermove", onMove);
  document.addEventListener("pointerup", onUp);
  document.addEventListener("pointercancel", onUp);
  window.addEventListener("blur", onUp);
}

function showFloatingDialog(selector) {
  const layer = $(selector);
  if (!layer) return;
  layer.classList.remove("hidden");
  bringModalToFront(layer);
  const box = layer.querySelector(".dialog-box, .viewer-box, .auth-box");
  if (box) {
    ensureFloatingDialogInteractive(layer);
    installMinimizeButtons();
    refreshWindowControlIcons(layer);
    ensureDialogResizable(layer);
    placeWindowAtCurrentPosition(box);
    bringModalToFront(layer);
  }
}

function openAppExternal(url) {
  const win = window.open(url, "_blank", "noopener,noreferrer");
  if (!win) {
    const msg = "浏览器阻止了新页面打开，请允许弹出窗口后重试。";
    const appsMsg = $("#appsMsg");
    const storeMsg = $("#storeMsg");
    if (appsMsg) appsMsg.textContent = msg;
    if (storeMsg) storeMsg.textContent = msg;
  }
  return !!win;
}

const MEDIA_PATH_KEY = "wanos_media_path";

const MEDIA_LIBRARIES_KEY = "wanos_media_libraries_v1";

let mediaPlayerHLS = null;

let mediaPlayerHLSScriptPromise = null;

let wanosPlyrAssetsPromise = null;

const wanosVideoPlayers = new WeakMap();

function loadWanosPlyr() {
  if (window.Plyr) return Promise.resolve(window.Plyr);
  if (wanosPlyrAssetsPromise) return wanosPlyrAssetsPromise;
  wanosPlyrAssetsPromise = Promise.all([
    "/assets/vendor/plyr/plyr.css?v=3.8.4"
  ].map(href => new Promise((resolve, reject) => {
    if (document.querySelector('link[href="' + href + '"]')) { resolve(); return; }
    const css = document.createElement("link");
    css.rel = "stylesheet";
    css.href = href;
    css.onload = resolve;
    css.onerror = reject;
    document.head.appendChild(css);
  }))).then(() => new Promise((resolve, reject) => {
    if (window.Plyr) { resolve(window.Plyr); return; }
    const script = document.createElement("script");
    script.src = "/assets/vendor/plyr/plyr.min.js?v=3.8.4";
    script.onload = () => window.Plyr ? resolve(window.Plyr) : reject(new Error("Plyr failed to load"));
    script.onerror = reject;
    document.head.appendChild(script);
  }));
  return wanosPlyrAssetsPromise;
}

function videoMimeFromURL(url, fallback) {
  const clean = String(url || "").split("?")[0].toLowerCase();
  if (fallback) return fallback;
  if (clean.endsWith(".m3u8")) return "application/x-mpegURL";
  if (clean.endsWith(".flv")) return "video/x-flv";
  if (clean.endsWith(".webm")) return "video/webm";
  if (clean.endsWith(".mov")) return "video/quicktime";
  if (clean.endsWith(".m4v")) return "video/mp4";
  if (clean.endsWith(".mp4")) return "video/mp4";
  return "video/mp4";
}

function videoPreviewVttURL(url, options = {}) {
  const explicit = String(options.previewPath || "").trim();
  if (explicit) return "/api/remote/video-preview-vtt?path=" + encodeURIComponent(explicit);
  try {
    const u = new URL(String(url || ""), location.href);
    const p = u.searchParams.get("path");
    if (p && /\/api\/(?:remote\/)?download$/.test(u.pathname)) {
      return "/api/remote/video-preview-vtt?path=" + encodeURIComponent(p);
    }
  } catch (_) {}
  return "";
}

async function enhanceWanosVideo(video, options = {}) {
  if (!video) return null;
  const Plyr = await loadWanosPlyr();
  const player = ensureWanosPlyrPlayer(video, Plyr, options);
  sizeWanosVideoShell(video, options);
  return player;
}

function sizeWanosVideoShell(video, options = {}) {
  if (!video) return;
  const shell = video.closest(".wanos-video-shell");
  if (!shell || shell.closest(".media-screen")) return;
  shell.style.width = "";
  shell.style.height = "";
}

function wrapWanosVideo(video, options = {}) {
  if (!video) return null;
  let shell = video.closest(".wanos-video-shell");
  if (!shell) {
    shell = document.createElement("div");
    shell.className = "wanos-video-shell";
    video.parentNode.insertBefore(shell, video);
    shell.appendChild(video);
  }
  return shell;
}

function ensureWanosPlyrPlayer(video, Plyr, options = {}) {
  if (!video) return null;
  const existing = wanosVideoPlayers.get(video);
  if (existing) {
    if (!options.previewThumbnailsSrc || video.dataset.wanosPreviewVtt === options.previewThumbnailsSrc) return existing;
    try { existing.destroy(); } catch (_) {}
    wanosVideoPlayers.delete(video);
  }
  video.controls = false;
  video.removeAttribute("controls");
  video.playsInline = true;
  video.preload = options.preload || "metadata";
  if (options.autoplay) video.autoplay = true;
  video.dataset.wanosPreviewVtt = options.previewThumbnailsSrc || "";
  const player = new Plyr(video, {
    controls: ["play-large", "play", "progress", "current-time", "duration", "mute", "volume", "settings", "pip", "airplay", "fullscreen"],
    settings: ["speed"],
    speed: { selected: 1, options: [0.5, 0.75, 1, 1.25, 1.5, 2] },
    ratio: null,
    previewThumbnails: options.previewThumbnailsSrc ? { enabled: true, src: options.previewThumbnailsSrc } : { enabled: false },
    i18n: {
      restart: "重新播放",
      rewind: "后退",
      play: "播放",
      pause: "暂停",
      fastForward: "快进",
      seek: "进度",
      played: "已播放",
      buffered: "已缓冲",
      currentTime: "当前时间",
      duration: "总时长",
      volume: "音量",
      mute: "静音",
      unmute: "取消静音",
      enableCaptions: "开启字幕",
      disableCaptions: "关闭字幕",
      enterFullscreen: "全屏",
      exitFullscreen: "退出全屏",
      frameTitle: "播放器",
      captions: "字幕",
      settings: "设置",
      pip: "画中画",
      menuBack: "返回",
      speed: "速度",
      normal: "正常"
    }
  });
  wanosVideoPlayers.set(video, player);
  return player;
}

function setWanosVideoVisible(video, visible) {
  if (!video) return;
  const player = wanosVideoPlayers.get(video);
  const shell = video.closest(".wanos-video-shell") || (player && player.closest ? player.closest(".wanos-video-shell") : null);
  video.classList.toggle("hidden", !visible);
  if (shell) shell.classList.toggle("hidden", !visible);
}

function disposeWanosVideo(root) {
  if (!root) return;
  const videos = root.tagName === "VIDEO" ? [root] : Array.from(root.querySelectorAll("video"));
  videos.forEach(video => {
    const player = wanosVideoPlayers.get(video);
    try { player ? player.pause() : video.pause(); } catch (_) {}
    try { video._wanosHLS && video._wanosHLS.destroy && video._wanosHLS.destroy(); } catch (_) {}
    video._wanosHLS = null;
    try { video.removeAttribute("src"); video.src = ""; video.load && video.load(); } catch (_) {}
    try { player && player.destroy && player.destroy(); } catch (_) {}
    wanosVideoPlayers.delete(video);
  });
}

async function playWanosVideo(video, url, options = {}) {
  if (!video || !url) return null;
  if (!options.previewThumbnailsSrc) options.previewThumbnailsSrc = videoPreviewVttURL(url, options);
  const player = await enhanceWanosVideo(video, options);
  const type = videoMimeFromURL(url, options.type);
  video.controls = false;
  video.removeAttribute("controls");
  try { video._wanosHLS && video._wanosHLS.destroy && video._wanosHLS.destroy(); } catch (_) {}
  video._wanosHLS = null;
  video.removeAttribute("src");
  if (type === "application/x-mpegURL") {
    const Hls = await loadMediaHLSScript();
    if (!Hls || !Hls.isSupported || !Hls.isSupported()) {
      try { video.src = url; } catch (_) {}
    } else {
    const hls = new Hls();
    hls.loadSource(url);
    hls.attachMedia(video);
    video._wanosHLS = hls;
    mediaPlayerHLS = hls;
    }
  } else {
    if (player && player.source !== undefined) {
      try {
        player.source = { type: "video", sources: [{ src: url, type }] };
      } catch (_) {
        video.src = url;
      }
    } else {
      video.src = url;
    }
    try { video.load && video.load(); } catch (_) {}
  }
  setWanosVideoVisible(video, true);
  sizeWanosVideoShell(video, options);
  if (options.autoplay) {
    try { await player.play(); } catch (_) {}
  }
  return player;
}

function normalizeMediaLibraryPath(path) {
  return String(path || "").replace(/\\/g, "/").replace(/\/+$/g, "").trim();
}

function migrateMediaLibraries() {
  if (localStorage.getItem(MEDIA_LIBRARIES_KEY)) return;
  const legacy = normalizeMediaLibraryPath(localStorage.getItem(MEDIA_PATH_KEY) || "");
  if (legacy) localStorage.setItem(MEDIA_LIBRARIES_KEY, JSON.stringify([{ path: legacy, name: mediaShortLabel(legacy, "\u5a92\u4f53\u76ee\u5f55") }]));
}

function mediaLibraries() {
  migrateMediaLibraries();
  try {
    const raw = JSON.parse(localStorage.getItem(MEDIA_LIBRARIES_KEY) || "[]");
    const seen = new Set();
    return (Array.isArray(raw) ? raw : []).map(item => {
      const path = normalizeMediaLibraryPath(item && (item.path || item.value || item));
      if (!path || seen.has(path)) return null;
      seen.add(path);
      return { path, name: String(item && item.name || mediaShortLabel(path, "\u5a92\u4f53\u76ee\u5f55")).trim(), type: String(item && item.type || "movie").trim() };
    }).filter(Boolean);
  } catch (_) { return []; }
}

function mediaScanRootLabel(v, fallback) {
  const name = String((v && (v.name || v.label || v.id)) || "").trim();
  const p = String((v && (v.path || v.mount_path || v.mountpoint || v.mount)) || fallback || "").trim();
  if (name && p) return name + "（" + p + "）";
  return name || p || "主目录";
}

async function getLibraryScanRoots(savedPath, fallbackName) {
  const libraries = mediaLibraries();
  if (libraries.length) return libraries;
  const path = String(savedPath || "").trim();
  if (path) return [{ name: fallbackName || "指定目录", path }];
  try {
    const data = await api("/api/volumes");
    const volumes = Array.isArray(data.volumes) ? data.volumes : [];
    const roots = volumes.map(v => {
      const p = String((v && (v.path || v.mount_path || v.mountpoint || v.mount)) || "").trim();
      if (!p || p === "/") return null;
      return { name: mediaScanRootLabel(v, p), path: p };
    }).filter(Boolean);
    if (roots.length) return roots;
  } catch (_) {}
  return [{ name: "全部存储", path: "" }];
}

function loadMediaHLSScript() {
  if (window.Hls) return Promise.resolve(window.Hls);
  if (mediaPlayerHLSScriptPromise) return mediaPlayerHLSScriptPromise;
  mediaPlayerHLSScriptPromise = new Promise((resolve, reject) => {
    const script = document.createElement("script");
    script.src = "/assets/hls.min.js?v=0.3.299";
    script.onload = () => window.Hls ? resolve(window.Hls) : reject(new Error("HLS 播放组件加载失败"));
    script.onerror = () => reject(new Error("HLS 播放组件加载失败"));
    document.head.appendChild(script);
  });
  return mediaPlayerHLSScriptPromise;
}

function mediaShortLabel(value, fallback) {
  const text = String(value || fallback || "").split("\\").join("/").trim();
  if (!text) return "主目录";
  const parts = text.split("/").filter(Boolean);
  const last = parts[parts.length - 1] || text;
  return last.length > 24 ? last.slice(0, 22) + "..." : last;
}

let musicList = [];

let musicIndex = -1;

function musicDisplayTitle(item) {
  const raw = item && (item.title || item.name) || "未命名音乐";
  return String(raw).replace(/\.[^.]+$/, "").replace(/[_]+/g, " ").trim() || raw;
}

function setRangeFill(el, percent) {
  if (!el) return;
  el.style.setProperty("--value", Math.max(0, Math.min(100, percent || 0)) + "%");
}

function updateMusicVolumeUI() {
  const audio = $("#musicAudio");
  const bar = $("#musicVolumeBar");
  const btn = $("#musicMuteBtn");
  if (!audio || !bar) return;
  const value = audio.muted ? 0 : Math.round(audio.volume * 100);
  bar.value = String(value);
  setRangeFill(bar, value);
  if (btn) btn.textContent = value <= 0 ? "🔇" : (value < 45 ? "🔉" : "🔊");
}

function fileKind(name) {
  const e = ext(name);
  if (["jpg","jpeg","png","gif","webp","bmp","svg","heic"].includes(e)) return "img";
  if (isVideoFile(name)) return "video";
  if (isAudioFile(name)) return "audio";
  if (["txt","log","md","conf","ini","yaml","yml"].includes(e)) return "text";
  if (e === "wpk") return "wpk";
  if (["apk","apks","xapk"].includes(e)) return "apk";
  if (["exe","msi"].includes(e)) return "exe";
  if (e === "zip") return "zip";
  if (["rar","7z","tar","gz","bz2","xz","tgz"].includes(e)) return "archive";
  if (e === "pdf") return "pdf";
  if (["html","htm","xml"].includes(e)) return "html";
  if (["doc","docx","wps"].includes(e)) return "word";
  if (["xls","xlsx","csv"].includes(e)) return "excel";
  if (["ppt","pptx"].includes(e)) return "ppt";
  if (["js","ts","css","json","go","py","sh","bat","ps1","php","java","c","cpp","h","rs"].includes(e)) return "code";
  return "file";
}

function isVideoFile(name) {
  return ["mp4","avi","3gp","rmvb","rm","flv","wmv","mkv","mov","mpeg","mpg","m4v","f4v","webm","ogg"].includes(ext(name));
}

function isAudioFile(name) {
  return ["mp3","wav","ogg","aac","flac","ape","m4a","mid","ram","amr","ac3","aiff","au","m4p","mmf","mpc","tta","vqf","wv","wma"].includes(ext(name));
}

function isPluginPreviewFile(name) {
  const e = ext(name);
  return isVideoFile(name) || ["docx","pptx","xls","xlsx","csv"].includes(e);
}

let previewViewerSeq = 0;

function isImagePreviewFile(name) { return ["jpg","jpeg","png","gif","webp","bmp","svg"].includes(ext(name)); }

function createPreviewViewerWindow(it, mode) {
  const template = $("#viewer");
  if (!template) return null;
  const seq = ++previewViewerSeq;
  const layer = template.cloneNode(true);
  layer.id = "previewViewer" + seq;
  layer.classList.remove("hidden", "maximized");
  layer.classList.add("viewer-instance");
  layer.querySelectorAll("[id]").forEach(el => { el.dataset.sourceId = el.id; el.removeAttribute("id"); });
  layer.style.left = "";
  layer.style.top = "";
  layer.style.right = "";
  layer.style.bottom = "";
  const box = layer.querySelector(".viewer-box");
  if (box) {
    box.classList.remove("maximized", "plugin", "audio-preview");
    box.dataset.minWidth = "460";
    box.dataset.minHeight = "320";
    box.style.left = (118 + ((seq - 1) % 7) * 26) + "px";
    box.style.top = (70 + ((seq - 1) % 7) * 22) + "px";
    box.style.transform = "none";
    box.style.width = "min(860px,calc(100vw - 160px))";
    box.style.height = "min(620px,calc(100vh - 132px))";
  }
  const q = sourceId => layer.querySelector('[data-source-id="' + sourceId + '"]') || layer.querySelector("#" + sourceId);
  const state = { item: it || null, media: null, zoom: 1, rotate: 0, mode: mode || "", imageQueue: [], imageIndex: -1, onKeyNavigate: null };
  const title = q("viewerTitle");
  if (title) title.textContent = it && it.name || "预览";
  const toolbar = q("viewerToolbar");
  const content = q("viewerContent");
  const minBtn = q("viewerMinBtn");
  const maxBtn = q("viewerMaxBtn");
  const closeBtn = q("viewerClose");
  const applyTransform = () => {
    if (!state.media || state.mode !== "image") return;
    state.media.style.transform = "scale(" + state.zoom + ") rotate(" + state.rotate + "deg)";
  };
  const setToolbarVisible = visible => {
    if (toolbar) toolbar.classList.toggle("hidden", !visible);
  };
  const setImageNavVisible = visible => {
    if (!toolbar) return;
    toolbar.querySelectorAll(".viewer-image-nav").forEach(btn => btn.classList.toggle("hidden", !visible));
  };
  const setMaximized = maximized => {
    if (!box) return;
    const currently = box.classList.contains("maximized") || layer.classList.contains("maximized");
    if (!!maximized !== currently) toggleDialogMaximize(box, maxBtn);
    layer.classList.toggle("maximized", box.classList.contains("maximized"));
    setWindowControlIcon(maxBtn, box.classList.contains("maximized") ? "restore" : "max", box.classList.contains("maximized") ? "还原" : "最大化");
  };
  if (minBtn) {
    setWindowControlIcon(minBtn, "min", "最小化");
    minBtn.onclick = e => { e.preventDefault(); e.stopPropagation(); minimizeLayer(layer); };
  }
  if (maxBtn) {
    setWindowControlIcon(maxBtn, "max", "最大化");
    maxBtn.onclick = e => { e.preventDefault(); e.stopPropagation(); setMaximized(!(box && box.classList.contains("maximized"))); };
  }
  const isFrontmost = () => {
    const visible = Array.from(document.querySelectorAll(".viewer:not(.hidden),.dialog:not(.hidden),.window:not(.hidden),.auth-layer:not(.hidden)"));
    let top = layer, topZ = Number(layer.style.zIndex) || 0;
    visible.forEach(el => {
      const z = Number(el.style.zIndex) || 0;
      if (z >= topZ) { top = el; topZ = z; }
    });
    return top === layer;
  };
  const onKeyDown = ev => {
    if (state.mode !== "image" || !state.onKeyNavigate || !isFrontmost()) return;
    if (ev.key !== "ArrowLeft" && ev.key !== "ArrowRight") return;
    ev.preventDefault();
    ev.stopPropagation();
    state.onKeyNavigate(ev.key === "ArrowRight" ? 1 : -1);
  };
  document.addEventListener("keydown", onKeyDown, true);
  if (closeBtn) {
    setWindowControlIcon(closeBtn, "close", "关闭");
    closeBtn.onclick = e => {
      e.preventDefault();
      e.stopPropagation();
      if (content) {
        disposeWanosVideo(content);
        content.innerHTML = "";
      }
      minimizedWindows.delete(layer.id);
      renderMinimizedTasks();
      document.removeEventListener("keydown", onKeyDown, true);
      layer.remove();
    };
  }
  const bindTool = (id, fn) => { const btn = q(id); if (btn) btn.onclick = fn; };
  if (toolbar && !toolbar.querySelector(".viewer-prev-btn")) {
    const prevBtn = document.createElement("button");
    prevBtn.type = "button";
    prevBtn.className = "viewer-tool viewer-image-nav viewer-prev-btn hidden";
    prevBtn.textContent = "上一张";
    prevBtn.title = "上一张";
    prevBtn.onclick = e => { e.preventDefault(); e.stopPropagation(); if (state.onKeyNavigate) state.onKeyNavigate(-1); };
    const nextBtn = document.createElement("button");
    nextBtn.type = "button";
    nextBtn.className = "viewer-tool viewer-image-nav viewer-next-btn hidden";
    nextBtn.textContent = "下一张";
    nextBtn.title = "下一张";
    nextBtn.onclick = e => { e.preventDefault(); e.stopPropagation(); if (state.onKeyNavigate) state.onKeyNavigate(1); };
    toolbar.prepend(prevBtn);
    toolbar.append(nextBtn);
  }
  bindTool("viewerZoomOutBtn", () => { state.zoom = Math.max(.2, Number((state.zoom - .1).toFixed(2))); applyTransform(); });
  bindTool("viewerZoomInBtn", () => { state.zoom = Math.min(5, Number((state.zoom + .1).toFixed(2))); applyTransform(); });
  bindTool("viewerRotateLeftBtn", () => { state.rotate -= 90; applyTransform(); });
  bindTool("viewerRotateRightBtn", () => { state.rotate += 90; applyTransform(); });
  bindTool("viewerResetBtn", () => { state.zoom = 1; state.rotate = 0; applyTransform(); });
  bindTool("viewerDownloadBtn", () => { if (state.item) download(state.item.path); });
  document.body.appendChild(layer);
  const head = layer.querySelector(".viewer-head");
  if (head && box) head.addEventListener("pointerdown", ev => { bringWindowToFront(layer); startWindowDrag(box, ev); });
  layer.addEventListener("pointerdown", () => bringWindowToFront(layer), true);
  ensureDialogResizable(layer);
  bringWindowToFront(layer);
  try { layer.tabIndex = -1; layer.focus({ preventScroll: true }); } catch (_) {}
  return { layer, box, content, toolbar, state, setToolbarVisible, setImageNavVisible, setMaximized, q };
}

function previewMedia(it, sourceItems) {
  const url = "/api/download?path=" + encodeURIComponent(it.path);
  const isImage = isImagePreviewFile(it.name);
  const win = createPreviewViewerWindow(it, isImage ? "image" : "video");
  if (!win) return;
  const box = win.content;
  if (!box) return;
  const renderImage = item => {
    const title = win.q("viewerTitle");
    if (title) title.textContent = item.name || "图片预览";
    win.state.item = item;
    win.state.media = null;
    win.state.zoom = 1;
    win.state.rotate = 0;
    box.innerHTML = "";
    const stage = document.createElement("div");
    stage.className = "viewer-stage";
    const img = document.createElement("img");
    img.src = "/api/download?path=" + encodeURIComponent(item.path);
    img.alt = item.name || "";
    win.state.media = img;
    stage.append(img);
    box.append(stage);
  };
  if (isImage) {
    const list = Array.isArray(sourceItems) && sourceItems.length ? sourceItems : items;
    win.state.imageQueue = list.filter(x => x && !x.dir && !x.volume && isImagePreviewFile(x.name || ""));
    win.state.imageIndex = win.state.imageQueue.findIndex(x => x.path === it.path);
    if (win.state.imageIndex < 0) {
      win.state.imageQueue.unshift(it);
      win.state.imageIndex = 0;
    }
    win.state.onKeyNavigate = step => {
      const queue = win.state.imageQueue || [];
      if (queue.length < 2) return;
      win.state.imageIndex = (win.state.imageIndex + step + queue.length) % queue.length;
      renderImage(queue[win.state.imageIndex]);
    };
    renderImage(it);
    win.setImageNavVisible((win.state.imageQueue || []).length > 1);
  } else {
    box.innerHTML = "";
    const stage = document.createElement("div");
    stage.className = "viewer-stage viewer-video-stage";
    const video = document.createElement("video");
    video.controls = true;
    video.playsInline = true;
    win.state.media = video;
    const shell = document.createElement("div");
    shell.className = "wanos-video-shell";
    shell.append(video);
    stage.append(shell);
    playWanosVideo(video, url, { autoplay: false }).catch(() => {
      video.src = url;
    });
    box.append(stage);
  }
  win.setToolbarVisible(isImage);
  if (!isImage) win.setImageNavVisible(false);
  ["viewerZoomOutBtn","viewerZoomInBtn","viewerRotateLeftBtn","viewerRotateRightBtn","viewerResetBtn"].forEach(id => { const btn = win.q(id); if (btn) btn.disabled = !isImage; });
}

function openPluginPreview(it) {
  const src = "/api/download?path=" + encodeURIComponent(it.path);
  const win = createPreviewViewerWindow(it, "plugin");
  if (!win || !win.content) return;
  if (win.box) win.box.classList.add("plugin");
  win.setToolbarVisible(false);
  win.content.innerHTML = "<iframe scrolling=\"auto\" src=\"/preview/preview.html?src=" + encodeURIComponent(src) + "&name=" + encodeURIComponent(it.name) + "&ext=" + encodeURIComponent(ext(it.name)) + "&v=" + Date.now() + "\"></iframe>";
}

function openAudioPreview(it) {
  const src = "/api/download?path=" + encodeURIComponent(it.path);
  const win = createPreviewViewerWindow(it, "audio");
  if (!win || !win.content) return;
  if (win.box) win.box.classList.add("audio-preview");
  win.setToolbarVisible(false);
  win.content.innerHTML = '<div class="viewer-audio-stage"><iframe scrolling="no" src="/preview/preview.html?src=' + encodeURIComponent(src) + '&name=' + encodeURIComponent(it.name) + '&ext=' + encodeURIComponent(ext(it.name)) + '&v=' + Date.now() + '"></iframe></div>';
}

function preview(it) {
  const url = "/api/download?path=" + encodeURIComponent(it.path);
  const e = ext(it.name);
  if (isImagePreviewFile(it.name) || isVideoFile(it.name)) {
    previewMedia(it);
    return;
  }
  if (isAudioFile(it.name)) {
    openAudioPreview(it);
    return;
  }
  if (isPluginPreviewFile(it.name)) {
    openPluginPreview(it);
    return;
  }
  const win = createPreviewViewerWindow(it, e === "pdf" ? "pdf" : "text");
  if (!win || !win.content) return;
  win.setToolbarVisible(false);
  win.content.innerHTML = "";
  if (e === "pdf") { const f = document.createElement("iframe"); f.src = url; win.content.append(f); }
  else { fetch(url,{credentials:"same-origin"}).then(r=>r.text()).then(t=>{ const pre=document.createElement("pre"); pre.textContent=t.slice(0,200000); win.content.append(pre); }).catch(()=>download(it.path)); }
}

let fileTaskSeq = 1;

let fileTasks = [];

let fileTaskActiveTab = "upload";

function fileTaskNameFromPath(path) {
  return String(path || "").split(/[\\/]+/).filter(Boolean).pop() || "文件";
}

function createFileTask(type, name, size, path) {
  const task = { id: fileTaskSeq++, type, name: name || fileTaskNameFromPath(path), size: Number(size || 0), path: path || "", progress: 0, status: "queued", message: "等待中", createdAt: Date.now(), updatedAt: Date.now() };
  fileTasks.unshift(task);
  openFileTaskPanel(type);
  renderFileTasks();
  return task;
}

function updateFileTask(task, patch) {
  if (!task) return;
  Object.assign(task, patch || {}, { updatedAt: Date.now() });
  renderFileTasks();
}

function fileTaskStatusText(task) {
  if (!task) return "-";
  if (task.status === "done") return "完成";
  if (task.status === "fail") return "失败";
  if (task.status === "running") return task.type === "upload" ? "上传中" : "下载中";
  return "等待";
}

function renderFileTasks() {
  const box = $("#fileTaskList");
  if (!box) return;
  const active = fileTasks.filter(t => t.status === "running" || t.status === "queued").length;
  document.querySelectorAll("[data-file-task-tab]").forEach(btn => btn.classList.toggle("active", btn.dataset.fileTaskTab === fileTaskActiveTab));
  const badge = $("#fileTaskBadge");
  if (badge) {
    badge.textContent = String(active);
    badge.classList.toggle("hidden", active <= 0);
  }
  const visibleTasks = fileTasks.filter(t => t.type === fileTaskActiveTab);
  if (!visibleTasks.length) {
    box.innerHTML = '<div class="file-task-empty"><div class="file-task-empty-icon"></div><div>暂无文件任务</div></div>';
    return;
  }
  box.innerHTML = visibleTasks.slice(0, 80).map(task => {
    const pct = Math.max(0, Math.min(100, Math.round(Number(task.progress) || 0)));
    const typeText = task.type === "upload" ? "上传" : "下载";
    const sizeText = task.size ? " · " + fmtSize(task.size) : "";
    const msg = task.message || fileTaskStatusText(task);
    return '<div class="file-task-row ' + escapeAttr(task.type) + ' ' + escapeAttr(task.status) + '">' +
      '<div class="file-task-ico">' + (task.type === "upload" ? "↑" : "↓") + '</div>' +
      '<div class="file-task-main"><div class="file-task-name" title="' + escapeAttr(task.name) + '">' + escapeHTML(task.name) + '</div><div class="file-task-sub">' + escapeHTML(typeText + sizeText + " · " + msg) + '</div><div class="file-task-bar"><span style="width:' + pct + '%"></span></div></div>' +
      '<div class="file-task-state">' + escapeHTML(fileTaskStatusText(task)) + '</div></div>';
  }).join("");
}

function openFileTaskPanel(tab) {
  if (tab === "upload" || tab === "download") fileTaskActiveTab = tab;
  const panel = $("#fileTaskPanel");
  if (panel) panel.classList.remove("hidden");
  renderFileTasks();
}

function download(p) {
  const task = createFileTask("download", fileTaskNameFromPath(p), 0, p);
  updateFileTask(task, { status: "running", progress: 10, message: "已提交到浏览器下载" });
  const url = "/api/download?download=1&path=" + encodeURIComponent(p);
  const a = document.createElement("a");
  a.href = url;
  a.download = fileTaskNameFromPath(p);
  a.style.display = "none";
  document.body.appendChild(a);
  a.click();
  setTimeout(() => { a.remove(); updateFileTask(task, { status: "done", progress: 100, message: "浏览器已接管下载" }); }, 900);
}

function closeSystemModal(result = false) {
  const modal = $("#systemModalDialog");
  modal.classList.add("hidden");
  modal.classList.remove("no-backdrop");
  $("#systemModalValueWrap").classList.add("hidden");
  $("#systemModalCancelBtn").classList.add("hidden");
  $("#systemModalExtraBtn").classList.add("hidden");
  $("#systemModalCopyBtn").classList.add("hidden");
  $("#systemModalMsg").textContent = "";
  $("#systemModalMessage").textContent = "";
  $("#systemModalValue").value = "";
  const pending = pendingModal;
  pendingModal = null;
  if (pending && typeof pending.resolve === "function") pending.resolve(result);
}

function openSystemModal(cfg) {
  closeSystemModal(false);
  return new Promise(resolve => {
    pendingModal = { resolve, type: cfg.type || "alert", value: cfg.value || "" };
    $("#systemModalTitle").textContent = cfg.title || "提示";
    $("#systemModalMessage").textContent = cfg.message || "";
    $("#systemModalMsg").textContent = "";
    $("#systemModalOkBtn").textContent = cfg.okText || (cfg.type === "confirm" ? "确定" : "知道了");
    $("#systemModalCancelBtn").textContent = cfg.cancelText || "取消";
    $("#systemModalValueLabel").textContent = cfg.label || "内容";
    const valueWrap = $("#systemModalValueWrap");
    const valueInput = $("#systemModalValue");
    const cancelBtn = $("#systemModalCancelBtn");
    const extraBtn = $("#systemModalExtraBtn");
    const copyBtn = $("#systemModalCopyBtn");
    valueWrap.classList.add("hidden");
    cancelBtn.classList.add("hidden");
    extraBtn.classList.add("hidden");
    copyBtn.classList.add("hidden");
    if (cfg.type === "confirm") {
      cancelBtn.classList.remove("hidden");
      if (cfg.extraText) {
        extraBtn.textContent = cfg.extraText;
        extraBtn.classList.remove("hidden");
      }
    } else if (cfg.type === "value") {
      valueWrap.classList.remove("hidden");
      copyBtn.classList.remove("hidden");
      valueInput.value = cfg.value || "";
      setTimeout(() => { valueInput.focus(); valueInput.select(); }, 0);
    }
    const modal = $("#systemModalDialog");
    const box = modal && modal.querySelector(".dialog-box");
    if (modal) {
      modal.classList.remove("hidden");
      modal.classList.toggle("no-backdrop", !!cfg.noBackdrop);
      modal.style.setProperty("z-index", "2147483640", "important");
      modal.style.left = "";
      modal.style.top = "";
      modal.style.right = "";
      modal.style.bottom = "";
      modal.style.transform = "";
      modal.style.margin = "";
    }
    if (box) {
      box.dataset.floatingPlaced = "";
      box.classList.remove("maximized");
      box.style.position = "";
      box.style.left = "";
      box.style.top = "";
      box.style.right = "";
      box.style.bottom = "";
      box.style.transform = "";
      box.style.margin = "";
      box.style.width = "";
      box.style.height = "";
      box.style.maxHeight = "";
    }
    if (modal) {
      ensureFloatingDialogInteractive(modal);
      modal.style.setProperty("z-index", "2147483640", "important");
    }
  });
}

function uiAlert(message, title = "提示") {
  return openSystemModal({ type: "alert", title, message, okText: "知道了" });
}

function uiConfirm(message, title = "确认", okText = "确定", cancelText = "取消") {
  return openSystemModal({ type: "confirm", title, message, okText, cancelText });
}

function openShareDialog(it) {
  pendingSharePath = it.path;
  $("#shareFileText").textContent = "分享：" + it.name;
  resetShareDialog();
  showFloatingDialog("#shareDialog");
  const share = $("#shareDialog");
  const box = share && share.querySelector(".dialog-box");
  if (share) {
    floatingWindowZ = Math.max(floatingWindowZ, 10110);
    bringWindowToFront(share);
  }
  if (box) {
    box.dataset.floatingPlaced = "";
    box.style.left = "";
    box.style.top = "";
    box.style.right = "";
    box.style.bottom = "";
    box.style.transform = "";
    box.style.margin = "";
  }
  ensureTunnelInfoForShare();
}

function resetShareDialog() {
  $("#shareResult").classList.add("hidden");
  $("#shareQrWrap").classList.add("hidden");
  $("#shareQrBox").innerHTML = "";
  $("#shareMsg").textContent = "";
  $("#shareCopyBtn").dataset.link = "";
  $("#shareCopyBtn").dataset.lanLink = "";
  $("#shareCopyBtn").dataset.publicLink = "";
  $("#shareCopyBtn").dataset.code = "";
  pendingShareCopyLinks = { lan: "", public: "", code: "", source: "" };
  $("#shareLinkInput").value = "";
  $("#shareCodeResult").textContent = "";
  setShareExpire(0);
  setShareCodeMode("random");
  $("#shareAutoFillCode").checked = true;
  $("#shareAccessLimit").value = "0";
  syncShareDomainOption();
}

function syncShareDomainOption() {
  const row = $("#shareDomainRow");
  const box = $("#shareUseCustomDomain");
  const hint = $("#shareDomainHint");
  if (!row || !box || !hint) return;
  const customBase = customShareBaseFromTunnel();
  const enabled = !!customBase;
  row.classList.remove("hidden");
  box.disabled = !enabled;
  box.checked = enabled;
  hint.textContent = enabled ? ("自己的域名：" + customBase) : "默认只生成局域网链接；在网络管理里配置公网 IP/DDNS 或绑定自己的域名后可使用公网分享。";
}

function randomShareCode() {
  const chars = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
  let out = "";
  const arr = new Uint32Array(6);
  if (window.crypto && window.crypto.getRandomValues) window.crypto.getRandomValues(arr);
  for (let i = 0; i < 6; i++) out += chars[(arr[i] || Math.floor(Math.random() * chars.length)) % chars.length];
  return out;
}

function setShareExpire(days) {
  $("#shareExpireGroup").querySelectorAll("button").forEach(btn => btn.classList.toggle("active", btn.dataset.days === String(days)));
}

function setShareCodeMode(mode) {
  $("#shareCodeModeGroup").querySelectorAll("button").forEach(btn => btn.classList.toggle("active", btn.dataset.mode === mode));
  const input = $("#shareCodeInput");
  const randomBtn = $("#shareRandomCodeBtn");
  const autoFill = $("#shareAutoFillCode");
  input.readOnly = mode !== "custom";
  if (mode === "none") {
    input.value = "";
    if (randomBtn) randomBtn.disabled = true;
    if (autoFill) { autoFill.checked = false; autoFill.disabled = true; }
    return;
  }
  if (randomBtn) randomBtn.disabled = false;
  if (autoFill) { autoFill.disabled = false; if (!autoFill.checked) autoFill.checked = true; }
  if (mode === "random" || !input.value.trim()) input.value = randomShareCode();
  if (mode === "custom") setTimeout(() => input.focus(), 20);
}

function customShareBaseFromTunnel() {
  const url = tunnelInfo && tunnelInfo.custom_share_url ? String(tunnelInfo.custom_share_url).trim() : "";
  return url ? url.replace(/\/$/, "") : "";
}

function shareLinkWithSelectedDomain(baseLink) {
  const box = $("#shareUseCustomDomain");
  const customBase = customShareBaseFromTunnel();
  if (!baseLink || !box || !box.checked || !customBase) return baseLink;
  try {
    const u = new URL(baseLink, location.href);
    return customBase + u.pathname + u.search + u.hash;
  } catch (_) {
    return baseLink;
  }
}

function publicShareBaseFromTunnel() {
  const customBase = customShareBaseFromTunnel();
  if (customBase) return customBase;
  const url = tunnelInfo && tunnelInfo.public_url ? String(tunnelInfo.public_url).trim() : "";
  return url ? url.replace(/\/$/, "") : "";
}

function linkWithBase(baseLink, base) {
  if (!baseLink || !base) return "";
  try {
    const u = new URL(baseLink, location.href);
    return base + u.pathname + u.search + u.hash;
  } catch (_) { return ""; }
}

function fallbackShareLink(id) {
  const cleanID = String(id || "").trim();
  if (!cleanID) return "";
  return location.origin.replace(/\/$/, "") + "/s/" + encodeURIComponent(cleanID);
}

function currentShareLink(baseLink, code) {
  return shareLinkWithSelectedDomain(baseLink);
}

function formatShareCopyText(link, code = "") {
  const cleanLink = String(link || "").trim();
  const cleanCode = String(code || "").trim();
  if (!cleanLink) return "";
  return cleanCode ? ("链接：" + cleanLink + "\n提取码：" + cleanCode) : ("链接：" + cleanLink);
}

function shareCopyLinks(baseLink, code = "") {
  const lan = String(baseLink || "").trim();
  const publicBase = publicShareBaseFromTunnel();
  return { lan, public: linkWithBase(lan, publicBase), code: code || "" };
}

async function ensureTunnelInfoForShare() {
  if (tunnelInfo) return;
  try { tunnelInfo = await api("/api/tunnel/status"); syncShareDomainOption(); } catch (_) {}
}

function openShareLinkChoiceDialog(links, source = "") {
  pendingShareCopyLinks = { lan: links.lan || "", public: links.public || "", code: links.code || "", source };
  $("#shareLinkChoiceText").textContent = source ? "选择要复制的分享链接：" + source : "选择要复制的分享链接。";
  $("#shareLinkChoiceMsg").textContent = links.public ? "" : "公网分享链接需要先开启远程访问或绑定自己的域名。";
  $("#copyLanShareBtn").disabled = !links.lan;
  $("#copyPublicShareBtn").disabled = !links.public;
  showFloatingDialog("#shareLinkChoiceDialog");
}

async function copyListShareLink(it) {
  await ensureTunnelInfoForShare();
  const links = shareCopyLinks(it.link || fallbackShareLink(it.id), it.code || "");
  openShareLinkChoiceDialog(links, it.name || "分享文件");
}

async function writeClipboard(text) {
  if (navigator.clipboard && window.isSecureContext) {
    await navigator.clipboard.writeText(text);
    return;
  }
  const ta = document.createElement("textarea");
  ta.value = text;
  ta.setAttribute("readonly", "");
  ta.style.position = "fixed";
  ta.style.left = "-9999px";
  document.body.append(ta);
  ta.select();
  const ok = document.execCommand("copy");
  ta.remove();
  if (!ok) throw new Error("copy failed");
}

function parentPath(p){ if(p==="/") return "/"; const x=p.split("/").filter(Boolean); x.pop(); return x.length ? "/" + x.join("/") : "/"; }

function ext(name){ const i=name.lastIndexOf("."); return i>=0 ? name.slice(i+1).toLowerCase() : ""; }

function fmtSize(n){ if(!n) return "0 B"; const u=["B","KB","MB","GB","TB"]; let i=0; while(n>=1024 && i<u.length-1){ n/=1024; i++; } return n.toFixed(n>=10||i===0?0:1) + " " + u[i]; }

function fmtDate(v){ if(!v) return ""; const d=new Date(v); return Number.isNaN(d.getTime()) ? v : d.toLocaleString("zh-CN",{month:"2-digit",day:"2-digit",hour:"2-digit",minute:"2-digit"}); }

function mobileShortTaskTitle(title) {
  const map = { "我的存储": "存储", "应用商店": "应用", "下载中心": "下载", "远程访问": "远程", "网络共享": "共享", "网站部署": "网站", "任务管理器": "任务", "系统设置": "设置" };
  return map[title] || (title && title.length > 2 ? title.slice(0, 2) : title) || "窗口";
}

function minimizableTitle(el) {
  if (!el) return "窗口";
  let title = "";
  if (el.id === "fileWindow") title = "我的存储";
  else {
    const node = el.querySelector(".dialog-head strong, .viewer-head strong, .titlebar .title");
    title = (node && node.textContent.trim()) || el.getAttribute("title") || "窗口";
  }
  return isMobileLayout() ? mobileShortTaskTitle(title) : title;
}

function builtinMinimizedIcon(el, title) {
  const id = String(el && el.id || "").toLowerCase();
  const text = String(title || "").toLowerCase();
  const pick = name => "/assets/icons/" + name + ".png?v=0.3.92";
  const rows = [
    [/filewindow|storage|disk|volume|cleanup|trash|我的存储|存储|磁盘|清理|回收站/i, "storage"],
    [/store|appstore|应用商店|应用中心/i, "store"],
    [/apps|应用导航|应用/i, "apps"],
    [/download|aria|bt|transmission|下载/i, "downloads"],
    [/remote|tunnel|远程|内网穿透/i, "remote"],
    [/network|wifi|samba|share|webdav|网络|共享/i, "share"],
    [/website|site|网站/i, "website"],
    [/docker|容器/i, "docker"],
    [/cron|schedule|计划|定时/i, "cron"],
    [/task|任务管理/i, "start_task"],
    [/settings|system|update|power|系统|设置|更新|重启|关机/i, "settings"],
    [/member|account|user|成员|账号|用户/i, "start_device"],
    [/media|video|player|媒体|视频|播放/i, "media"],
    [/music|音乐/i, "music"],
    [/album|photo|相册|图库/i, "album"],
    [/alist|openlist/i, "alist"],
    [/terminal|ttyd|终端/i, "terminal"],
    [/docs|help|说明|文档/i, "docs"],
    [/backend|后端/i, "backend"]
  ];
  const hay = id + " " + text;
  for (const [re, icon] of rows) if (re.test(hay)) return pick(icon);
  return pick("app");
}

function minimizableIcon(el, title) {
  if (!el) return "";
  const icon = (el.dataset && el.dataset.appIcon) || "";
  if (icon) return icon;
  const img = el.querySelector(".dialog-head img, .viewer-head img, .app-desktop-glyph img, .app-nav-icon img");
  const src = img && img.getAttribute("src") || "";
  if (src) return src;
  return builtinMinimizedIcon(el, title || minimizableTitle(el));
}

function minimizeLayer(el) {
  if (!el || el.classList.contains("hidden")) return;
  const id = el.id || ("minwin-" + Date.now().toString(36));
  if (!el.id) el.id = id;
  const title = minimizableTitle(el);
  const icon = minimizableIcon(el, title);
  minimizedWindows.set(id, { id, title, icon, el });
  el.classList.add("hidden");
  if (id === "fileWindow") $("#taskFile").classList.add("hidden");
  renderMinimizedTasks();
}

function restoreMinimized(id) {
  const item = minimizedWindows.get(id);
  if (!item) return;
  item.el.classList.remove("hidden");
  bringWindowToFront(item.el);
  if (id === "fileWindow") $("#taskFile").classList.remove("hidden");
  const box = item.el.classList.contains("window") ? item.el : item.el.querySelector(".dialog-box, .viewer-box, .auth-box") || item.el;
  box.classList.remove("restore-pop");
  void box.offsetWidth;
  box.classList.add("restore-pop");
  setTimeout(() => box.classList.remove("restore-pop"), 320);
  minimizedWindows.delete(id);
  renderMinimizedTasks();
}

function renderMinimizedTasks() {
  const box = $("#minimizedTasks");
  if (!box) return;
  box.innerHTML = "";
  minimizedWindows.forEach(item => {
    const btn = document.createElement("button");
    btn.className = "minimized-task";
    btn.title = "还原 " + item.title;
    const icon = document.createElement("span");
    icon.className = "minimized-task-icon";
    icon.setAttribute("aria-hidden", "true");
    if (item.icon) icon.style.backgroundImage = "url('" + String(item.icon).replace(/'/g, "%27") + "')";
    const label = document.createElement("span");
    label.className = "minimized-task-title";
    label.textContent = item.title;
    btn.append(icon, label);
    btn.onclick = () => restoreMinimized(item.id);
    box.append(btn);
  });
}

const WINDOW_CONTROL_SVG = {
  min: '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8h10"/></svg>',
  max: '<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="4" y="4" width="8" height="8"/></svg>',
  restore: '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M6 4h6v6"/><rect x="4" y="6" width="6" height="6"/></svg>',
  close: '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8"/><path d="M12 4l-8 8"/></svg>'
};

function setWindowControlIcon(btn, type, label) {
  if (!btn) return;
  btn.classList.remove("window-control-min", "window-control-max", "window-control-restore", "window-control-close");
  btn.classList.add("window-control", "window-control-" + type);
  btn.title = label;
  btn.setAttribute("aria-label", label);
  if (typeof WINDOW_CONTROL_SVG !== "undefined") btn.innerHTML = WINDOW_CONTROL_SVG[type] || "";
}

function refreshWindowControlIcons(scope) {
  const root = scope || document;
  root.querySelectorAll(".window-min-btn").forEach(btn => setWindowControlIcon(btn, "min", "最小化"));
  setWindowControlIcon($("#maxWinBtn"), $("#maxWinBtn")?.classList.contains("restore") ? "restore" : "max", $("#maxWinBtn")?.classList.contains("restore") ? "还原" : "最大化");
  setWindowControlIcon($("#viewerMaxBtn"), $("#viewer")?.classList.contains("maximized") ? "restore" : "max", $("#viewer")?.classList.contains("maximized") ? "还原" : "最大化");
  root.querySelectorAll("button.dialog-max-btn").forEach(btn => {
    const box = btn.closest(".dialog-box");
    const restored = box && box.classList.contains("maximized");
    setWindowControlIcon(btn, restored ? "restore" : "max", restored ? "还原" : "放大");
  });
  setWindowControlIcon($("#closeWinBtn"), "close", "关闭");
  setWindowControlIcon($("#viewerClose"), "close", "关闭");
  root.querySelectorAll(".dialog-head button:not(.window-min-btn):not(.dialog-max-btn)").forEach(btn => setWindowControlIcon(btn, "close", "关闭"));
  root.querySelectorAll(".download-window-actions .window-min-btn").forEach(btn => setWindowControlIcon(btn, "min", "最小化"));
  root.querySelectorAll(".download-window-actions .dialog-max-btn").forEach(btn => {
    const box = btn.closest(".dialog-box");
    const restored = box && box.classList.contains("maximized");
    setWindowControlIcon(btn, restored ? "restore" : "max", restored ? "还原" : "最大化");
  });
  root.querySelectorAll(".download-window-actions .window-control-close").forEach(btn => setWindowControlIcon(btn, "close", "关闭"));
}

function installMinimizeButtons() {
  const bindMinButton = (btn, host) => {
    if (!btn || !host || btn.dataset.minimizeReady === "1") return;
    btn.dataset.minimizeReady = "1";
    btn.addEventListener("pointerdown", e => { e.stopPropagation(); });
    btn.addEventListener("click", e => { e.preventDefault(); e.stopPropagation(); minimizeLayer(host); });
  };
  const add = (host, head, before) => {
    if (!host || !head) return;
    if (["welcomeDialog", "passwordDialog", "forgotDialog", "operationProgress"].includes(host.id)) return;
    let btn = head.querySelector(".window-min-btn");
    if (!btn) {
      btn = document.createElement("button");
      btn.type = "button";
      btn.className = "window-min-btn";
      btn.title = "最小化";
      btn.setAttribute("aria-label", "最小化");
      btn.textContent = "最小化";
      head.insertBefore(btn, before || head.querySelector("button") || null);
    }
    bindMinButton(btn, host);
  };
  document.querySelectorAll(".dialog").forEach(layer => add(layer, layer.querySelector(".dialog-head")));
  document.querySelectorAll(".viewer").forEach(layer => add(layer, layer.querySelector(".viewer-head")));
  const win = $("#fileWindow");
  const actions = win && win.querySelector(".win-actions");
  if (win && actions && !actions.querySelector(".window-min-btn")) add(win, actions, $("#maxWinBtn"));
}

function isMobileLayout(){ return window.matchMedia("(max-width:720px)").matches; }

function clamp(v,min,max){ return Math.max(min,Math.min(max,v)); }

async function openPathPicker(targetSelector, title, hint, options = {}) {
  const input = targetSelector ? $(targetSelector) : null;
  let cur = String(options.startPath || (input && input.value) || "/").trim() || "/";
  const box = document.createElement("div");
  box.style.cssText = "position:fixed;inset:0;z-index:2147483640;background:rgba(0,0,0,.35);display:flex;align-items:center;justify-content:center";
  box.innerHTML = '<div style="width:min(620px,92vw);max-height:76vh;background:#fff;border-radius:14px;box-shadow:0 18px 60px rgba(0,0,0,.2);display:flex;flex-direction:column;overflow:hidden;font-size:14px">' +
    '<div style="padding:16px 20px;border-bottom:1px solid #eee;display:flex;justify-content:space-between;align-items:center"><strong>' + escapeHTML(title || "选择文件夹") + '</strong><button type="button" data-x="close" style="border:0;background:none;font-size:20px;cursor:pointer">&times;</button></div>' +
    '<div style="padding:10px 20px;border-bottom:1px solid #eee"><input data-x="path" style="width:100%;box-sizing:border-box;padding:8px 10px;border:1px solid #ddd;border-radius:8px" value="' + escapeAttr(cur) + '"></div>' +
    '<div data-x="list" style="flex:1;overflow:auto;padding:8px 20px;min-height:180px"></div>' +
    '<div style="padding:12px 20px;border-top:1px solid #eee;display:flex;justify-content:flex-end;gap:8px"><button type="button" data-x="cancel" style="padding:8px 14px;border:1px solid #ddd;border-radius:8px;background:#fff;cursor:pointer">取消</button><button type="button" data-x="select" style="padding:8px 14px;border:0;border-radius:8px;background:#1677ff;color:#fff;cursor:pointer">选择当前文件夹</button></div></div>';
  document.body.append(box);
  const listEl = box.querySelector('[data-x="list"]');
  const pathEl = box.querySelector('[data-x="path"]');
  const close = () => box.remove();
  async function navigate(p) {
    cur = String(p || "/").trim() || "/";
    pathEl.value = cur;
    listEl.textContent = "正在读取目录。";
    try {
      const data = await api("/api/list?path=" + encodeURIComponent(cur));
      const items = (data.items || []).filter(it => it.dir);
      listEl.innerHTML = "";
      if (!items.length) listEl.textContent = "当前目录没有子文件夹。";
      items.forEach(it => {
        const b = document.createElement("button");
        b.type = "button";
        b.textContent = "\U0001f4c1 " + (it.name || it.path);
        b.style.cssText = "display:block;width:100%;text-align:left;padding:8px 10px;border:0;background:none;border-radius:6px;cursor:pointer";
        b.onmouseenter = () => b.style.background = "#f3f6fb";
        b.onmouseleave = () => b.style.background = "";
        b.onclick = () => navigate(it.path);
        listEl.append(b);
      });
    } catch (e) { listEl.textContent = "读取目录失败：" + (e && e.message || e); }
  }
  box.querySelector('[data-x="close"]').onclick = close;
  box.querySelector('[data-x="cancel"]').onclick = close;
  pathEl.onkeydown = e => { if (e.key === "Enter") navigate(pathEl.value); };
  box.querySelector('[data-x="select"]').onclick = () => {
    const chosen = pathEl.value.trim();
    if (input) input.value = chosen;
    if (typeof options.onSelect === "function") options.onSelect(chosen);
    close();
  };
  await navigate(cur);
}
