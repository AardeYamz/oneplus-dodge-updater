// UI for the step list, log and settings. All real work happens in the Rust side (src/) via window.toolbox (bridge.js).
const $ = (id) => document.getElementById(id);
const tb = window.toolbox;

// Mirrors scripts/update-lineage.ps1 / the "Manual flash" steps in docs/update-flow.md. `tap` is shown before running; `confirm` asks first; `pause` stops the autorun for a prompt before the step.
const STEPS = [
  { id: 'pickBuild', title: 'Pick the build', desc: 'Pick a build the ROM source lists, or choose a zip you already downloaded. Then press Run.', picker: true },
  { id: 'download', title: 'Download and verify', desc: "The ROM zip and the build's images (Settings lists them), each SHA-256 checked. Keeps files you already have if they match." },
  { id: 'extractFox', title: 'Extract OrangeFox', desc: 'Unzips the OrangeFox zip to artifacts\\fox-extract\\ and checks the recovery.img size.' },
  { id: 'flashLineageRecovery', title: 'Flash ROM recovery', desc: 'adb reboot bootloader → fastboot flash recovery → reboot to recovery.', confirm: 'Reboot to the bootloader and flash the ROM recovery?' },
  { id: 'sideloadRom', title: 'Sideload ROM', desc: 'Stopping near 47% with "Total xfer: 1.00x" is normal.', tap: 'On the phone: Apply update → Apply from ADB.' },
  { id: 'sideloadGapps', title: 'Switch slot, sideload MindTheGapps', desc: 'Do not reboot to system before this.', tap: 'On the phone: Advanced → Reboot to recovery, then Apply update → Apply from ADB. Make sure the slot switch really happened: a "sideload" state can be the old session.', confirm: 'Did the phone reboot to recovery (slot switch) and is it on Apply from ADB again?' },
  { id: 'waitBoot', title: 'First boot', desc: 'Waits for sys.boot_completed. The first boot can take several minutes.', tap: 'On the phone: Reboot system now.' },
  { id: 'flashFox', title: 'Flash OrangeFox', desc: 'Replaces the ROM recovery with OrangeFox. Keeps data.', confirm: 'Reboot to the bootloader and flash OrangeFox recovery?' },
  { id: 'pushInitBoot', title: 'Push init_boot for KernelSU-Next', desc: 'Copies the new build\'s init_boot.img to /sdcard/Download.', pause: 'The phone is still doing its first boot after OrangeFox. Wait for it to finish, then unlock it: storage stays unavailable while it is locked and the push fails.' },
  { id: 'patchKsu', title: 'Patch init_boot with KernelSU-Next', desc: 'Runs ksud from the installed KernelSU-Next manager APK on the phone (no root), with the KMI from Settings.' },
  { id: 'pullAndFlashKsu', title: 'Pull, check and flash the patched init_boot', desc: 'Checks vermagic matches the KMI before flashing.', confirm: 'Flash the patched init_boot?' },
  { id: 'backupBoot', title: 'Back up boot', desc: 'Pulls the live boot + init_boot partitions (needs root) to artifacts\\susfs\\backup\\. Keeps the existing backup if the phone already runs a SUSFS kernel.', pause: 'Root is needed from here on: unlock the phone and, in KernelSU-Next, allow superuser for Shell.' },
  { id: 'buildSusfs', title: 'Build SUSFS boot.img', desc: 'Downloads the KernelSU-Next + SUSFS kernel built for the running kernel commit (from the releases URL in Settings), checks its SHA-256, repacks it into the backed-up boot with magiskboot (needs root) and sets it in Settings. Flashes nothing.' },
  { id: 'flashSusfs', title: 'Flash SUSFS boot', desc: 'Verifies the SUSFS boot.img (susfs marker + KMI), then flashes it to the active boot slot and restores this build\'s stock init_boot. Re-run after every update, which overwrites boot.', confirm: 'Reboot to the bootloader and flash the SUSFS boot.img (plus stock init_boot)?' },
  { id: 'susfsCheck', title: 'Check SUSFS', desc: 'Reports susfs state, kernel, the KSU-Next manager version and whether modules are mounted. Warns if susfs is gone after an OTA, or the manager app is older than the kernel\'s API.' },
];

// Advanced: undo the SUSFS kernel swap. Not part of the main flow or Autorun.
const ADVANCED_STEPS = [
  { id: 'rollbackSusfs', title: 'Roll back to backup', desc: 'Restores the boot + init_boot saved by "Back up boot".', confirm: 'Reboot to the bootloader and restore the backed-up boot + init_boot?' },
];

// Settings rows: [key, label, folder]. A null key starts a group with that label.
const SETTINGS = [
  [null, 'Folders'],
  ['dataRoot', 'Data folder (holds artifacts\\ and platform-tools\\)', true],
  ['root', 'App folder (holds scripts\\)', true],
  ['platformTools', 'platform-tools folder (adb.exe / fastboot.exe)', true],
  [null, 'Device'],
  ['deviceName', 'Device name shown in the header', null],
  ['device', 'Device codename ({device} in the ROM API URL and zip pattern)', null],
  ['deviceAliases', 'Accepted device names over adb (comma-separated)', null],
  ['fastbootProducts', 'Accepted device names in fastboot (comma-separated)', null],
  ['recoverySize', 'recovery.img size in bytes (0 skips the check)', null],
  [null, 'ROM source'],
  ['romName', 'ROM name (shown in the header, and matched in SUSFS release notes)', null],
  ['romApi', 'ROM build API URL (LineageOS v2 style; {device} is replaced)', null],
  ['romZipPattern', 'ROM zip pattern ({version}, {date}, {device}, * wildcards)', null],
  ['versionProp', 'Property with the installed ROM version', null],
  ['romImages', 'Files to download with each build (comma-separated; include recovery.img and init_boot.img)', null],
  [null, 'GApps, recovery and root'],
  ['gapps', 'GApps zip', false],
  ['foxZip', 'OrangeFox zip', false],
  ['ksuPackage', 'KernelSU manager package name', null],
  ['ksuApk', 'KernelSU-Next manager APK (optional; read from the phone when empty)', false],
  ['ksuPatched', 'Patched init_boot file pattern in /sdcard/Download', null],
  ['kmi', 'KernelSU KMI', null],
  ['susfsBoot', 'SUSFS boot.img (KernelSU-Next + SUSFS kernel for this build)', false],
  ['susfsReleases', 'SUSFS kernel releases URL (GitHub API)', null],
  [null, 'Other'],
  ['dryRun', 'Dry run: print adb/fastboot commands instead of running them', null],
];

// Themed replacement for window.confirm(): resolves true on OK, false on Cancel/Esc.
function ask(title, body, { ok = 'OK', cancel = 'Cancel', cls = '', focusCancel = false } = {}) {
  return new Promise((resolve) => {
    const dlg = document.createElement('dialog');
    dlg.className = `ask ${cls}`;
    const h = document.createElement('h3');
    h.textContent = title;
    const p = document.createElement('p');
    p.textContent = body;
    const row = document.createElement('div');
    row.className = 'row';
    const yes = document.createElement('button');
    yes.className = 'primary';
    yes.textContent = ok;
    const no = document.createElement('button');
    no.textContent = cancel;
    row.append(yes, no);
    dlg.append(h, p, row);
    yes.onclick = () => dlg.close('ok');
    no.onclick = () => dlg.close('cancel');
    dlg.onclose = () => { dlg.remove(); resolve(dlg.returnValue === 'ok'); };
    document.body.append(dlg);
    dlg.showModal();
    (focusCancel ? no : yes).focus();
  });
}

let busy = false;
let cancelPressed = false; // the Cancel button: the user wants to stop, so no Retry is offered
const runners = [];

function log({ text, kind }) {
  const span = document.createElement('span');
  span.className = kind;
  span.textContent = text.endsWith('\n') ? text : text + '\n';
  $('log').append(span);
  $('log').scrollTop = $('log').scrollHeight;
}

// For the page's own lines; the Rust side stamps its lines the same way.
function note(text, kind) {
  log({ text: `[${new Date().toTimeString().slice(0, 8)}] ${text}`, kind });
}

// The header timer: one step, or a whole autorun including the time its prompts wait. Returns the function that stops it.
let autorunning = false;
function startTimer() {
  const started = Date.now();
  const show = () => {
    const s = Math.floor((Date.now() - started) / 1000);
    const text = [s >= 3600 && Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60].filter((n) => n !== false).map((n) => String(n).padStart(2, '0')).join(':');
    $('timer').textContent = '⏱ ' + text;
    return text;
  };
  $('timer').hidden = false;
  show();
  const id = setInterval(show, 500);
  return () => {
    clearInterval(id);
    return show();
  };
}

function setBusy(on) {
  busy = on;
  document.querySelectorAll('button:not(#cancel):not(#clear):not([data-yl-theme-toggle])').forEach((b) => (b.disabled = on));
  $('cancel').disabled = !on;
}

// Runs a step, and offers to run it again for as long as it fails. Resolves to the last result.
async function callWithRetry(s, args, li) {
  for (;;) {
    cancelPressed = false;
    const r = await call(s.id, typeof args === 'function' ? args() : args, li);
    if (!r || r.ok || cancelPressed) return r;
    const tap = s.tap ? `\n\nBefore retrying: ${s.tap}` : '';
    note(`"${s.title}" failed. Waiting for Retry or Stop.`, 'err');
    if (!(await ask(`${s.title} failed`, `${r.error}\n\nCheck the phone's screen and cable.${tap}`, { ok: 'Retry', cancel: 'Stop', focusCancel: true }))) return r;
  }
}

async function call(name, args, li) {
  if (busy) return null;
  setBusy(true);
  li?.classList.remove('done', 'failed');
  li?.classList.add('active');
  const stop = autorunning ? null : startTimer();
  const r = await tb.step(name, args);
  stop?.();
  li?.classList.remove('active');
  li?.classList.add(r.ok ? 'done' : 'failed');
  setBusy(false);
  refresh();
  return r;
}

function renderSteps() {
  for (const s of STEPS) {
    const li = document.createElement('li');
    li.className = 'step';
    li.innerHTML = `<h3><span></span><button class="primary">Run</button></h3><p></p>`;
    li.querySelector('span').textContent = s.title;
    li.querySelector('p').textContent = s.desc;
    if (s.tap) {
      const tap = document.createElement('div');
      tap.className = 'tap';
      tap.textContent = '📱 ' + s.tap;
      li.append(tap);
    }
    if (s.picker) li.append(buildPicker());
    const result = document.createElement('div');
    result.className = 'result';
    result.setAttribute('role', 'status'); // a screen reader reads the outcome once
    li.append(result);

    const run = async () => {
      if (s.confirm && !(await ask(s.title, s.confirm))) return false;
      const r = await callWithRetry(s, s.picker ? pickedBuild : {}, li);
      if (!r) return false;
      if (!r.ok) { result.textContent = '✖ ' + r.error; return false; }
      result.textContent = typeof r.result === 'string' ? r.result : s.id === 'susfsCheck' ? describeSusfs(r.result) : describeBuild(r.result);
      if (s.id === 'pickBuild') note(result.textContent, r.result.majorChange ? 'err' : 'ok');
      // Already on this nightly: report false so an autorun stops here, before any flash step (as update-lineage.ps1 does).
      return !(s.id === 'pickBuild' && r.result.alreadyInstalled);
    };
    li.querySelector('button').onclick = () => run();
    runners.push({ s, li, run });
    $('steps').append(li);
  }
}

// Advanced steps render like the main list but stay out of `runners`, so Autorun never runs them.
function renderAdvanced() {
  for (const s of ADVANCED_STEPS) {
    const li = document.createElement('li');
    li.className = 'step';
    li.innerHTML = `<h3><span></span><button class="primary">Run</button></h3><p></p>`;
    li.querySelector('span').textContent = s.title;
    li.querySelector('p').textContent = s.desc;
    const result = document.createElement('div');
    result.className = 'result';
    result.setAttribute('role', 'status');
    li.append(result);
    li.querySelector('button').onclick = async () => {
      if (s.confirm && !(await ask(s.title, s.confirm))) return;
      const r = await callWithRetry(s, {}, li);
      if (!r) return;
      result.textContent = r.ok ? r.result : '✖ ' + r.error;
    };
    $('advancedSteps').append(li);
  }
}

function describeSusfs(r) {
  const susfs = r.susfs.supported ? 'active' + (r.susfs.version ? ' ' + r.susfs.version : '') : 'NOT active';
  const parts = [`Kernel ${r.kernel}.`, `SUSFS ${susfs}.`, `Manager ${r.manager ?? 'not found'}.`, `Modules ${r.modules.mounted}/${r.modules.installed} mounted.`];
  if (r.warnings.length) parts.push('\n⚠ ' + r.warnings.join('\n⚠ '));
  return parts.join(' ');
}

function buildPicker() {
  const row = document.createElement('div');
  row.className = 'row pick';
  const select = document.createElement('select');
  select.id = 'build';
  select.append(new Option('Newest nightly', ''));
  const browse = document.createElement('button');
  browse.textContent = 'Choose file…';
  browse.onclick = async () => {
    const path = await tb.pick({ folder: false, current: 'artifacts\\lineage' });
    if (!path) return;
    select.querySelector('[data-file]')?.remove();
    const opt = new Option(`File: ${path.split(/[\\/]/).pop()}`, path);
    opt.dataset.file = '1';
    select.append(opt);
    select.value = path;
  };
  row.append(select, browse);
  return row;
}

// Step 1 arguments: a hand-chosen zip is sent as `file`, a listed nightly as its date.
function pickedBuild() {
  const opt = $('build').selectedOptions[0];
  return opt.dataset.file ? { file: opt.value } : { build: opt.value };
}

// Fills the dropdown from the API, keeping the current choice.
async function loadBuilds() {
  const r = await tb.step('listBuilds');
  if (!r.ok) return;
  const select = $('build');
  const chosen = select.value;
  const file = select.querySelector('[data-file]');
  select.replaceChildren(new Option('Newest nightly', ''), ...r.result.map((b) => new Option(`${b.date} (${(b.size / 1e9).toFixed(2)} GB)`, b.date)));
  if (file) select.append(file);
  select.value = chosen;
  if (select.selectedIndex < 0) select.value = '';
}

// Chains the steps from the chosen one. Phone taps and every `confirm` prompt (reboot, flash, slot switch) are asked at each step, autorun or not; Cancel in a prompt, a failed step or the Cancel button stops the run.
async function autorun() {
  if (busy || autorunning) return;
  const from = Number($('from').value);
  const todo = runners.slice(from);
  const flashes = todo.filter((r) => r.s.confirm).map((r) => '• ' + r.s.title).join('\n');
  if (!(await ask('Autorun', `Run ${todo.length} steps from "${todo[0].s.title}" to the end?\n\nThis reboots the phone and flashes:\n${flashes}\n\nYou'll be asked to confirm the phone taps and each flash or slot-switch question before its step.`, { ok: 'Start' }))) return;
  note('--- Autorun started ---', 'info');
  const stop = startTimer();
  autorunning = true;
  try {
    for (const { s, li, run } of todo) {
      if (s.tap && !(await ask(s.title, `📱 ${s.tap}\n\nOK when the phone is ready, Cancel to stop the autorun.`))) {
        note(`Autorun stopped before "${s.title}" after ${stop()}.`, 'err');
        return;
      }
      if (s.pause && !(await ask(s.title, `⏸ ${s.pause}\n\nOK to continue, Cancel to stop the autorun.`))) {
        note(`Autorun stopped before "${s.title}" after ${stop()}.`, 'err');
        return;
      }
      if (!(await run())) {
        note(`Autorun stopped at "${s.title}" after ${stop()}.`, 'err');
        return;
      }
    }
    note(`--- Autorun finished in ${stop()} ---`, 'ok');
  } finally {
    autorunning = false;
    stop();
  }
}

function describeBuild(b) {
  const gb = (b.size / 1e9).toFixed(2);
  let text = `Target ${b.filename} (${gb} GB). Installed: ${b.current || 'phone not in adb'}.`;
  if (b.alreadyInstalled) text += ' Already on this build.';
  if (b.majorChange) text += " ⚠ Major version change: back up and check the ROM's upgrade guide for a required wipe first.";
  return text;
}

function updateSubtitle(s) {
  const sub = $('subtitle');
  if (sub) sub.textContent = `${s.deviceName || s.device} · ${s.romName}`;
}

async function refresh() {
  if (busy) return;
  const r = await tb.step('status');
  if (!r.ok) return;
  const s = r.result;
  $('state').textContent = s.state;
  $('state').className = 'pill ' + s.state;
  const bits = [s.version, s.kernel && 'kernel ' + s.kernel, s.slot && 'slot ' + s.slot, s.adbVersion].filter(Boolean);
  $('info').textContent = bits.join(' · ');
  if (/1\.0\.39/.test(s.adbVersion)) $('info').textContent += ' ⚠ old adb: set the platform-tools folder in Settings';
  if (s.lastStep) $('info').textContent += ` ⚠ the last run stopped during ${s.lastStep}; check the phone before you continue`;
}

async function renderSettings() {
  const s = await tb.getSettings();
  const box = $('settings');
  box.innerHTML = '';
  for (const [key, label, folder] of SETTINGS) {
    if (key === null) {
      const h = document.createElement('h4');
      h.textContent = label;
      box.append(h);
      continue;
    }
    const l = document.createElement('label');
    l.textContent = label;
    const row = document.createElement('div');
    row.className = 'row';
    const input = document.createElement('input');
    if (key === 'dryRun') {
      input.type = 'checkbox';
      input.checked = s[key] === 'true';
      $('dryrun').hidden = !input.checked;
      input.onchange = () => {
        $('dryrun').hidden = !input.checked;
        tb.setSettings({ [key]: String(input.checked) });
      };
    } else {
      input.value = s[key];
      input.onchange = () => {
        s[key] = input.value.trim();
        tb.setSettings({ [key]: s[key] });
        updateSubtitle(s);
      };
    }
    row.append(input);
    if (folder !== null) {
      const b = document.createElement('button');
      b.textContent = 'Browse…';
      b.onclick = async () => {
        const p = await tb.pick({ folder, current: input.value });
        if (p) { input.value = p; s[key] = p; await tb.setSettings({ [key]: p }); updateSubtitle(s); refresh(); }
      };
      row.append(b);
    }
    box.append(l, row);
  }
  updateSubtitle(s);
}

// What the silence means depends on how far the transfer got.
function sideloadStall({ secs, pct }) {
  const again = 'Stopping it means running this step again.';
  if (pct >= 45) return [`Sideload quiet at ${pct}%`, `The pause near 47% is normal while the phone installs, but it has lasted ${secs} seconds. If the phone's screen shows it is still working, keep waiting.\n\n${again}`];
  const where = pct == null ? 'before the transfer started' : `at ${pct}%`;
  return ['Sideload looks stuck', `No new output for ${secs} seconds, ${where}. This is not the usual pause near 47%: check the cable and the phone's screen.\n\n${again}`];
}

tb.onLog(log);
// A flash or sideload that looks stuck: ask whether to stop it. `null` means it ended or moved, so the question goes away.
tb.onStall(async (p) => {
  const open = document.querySelector('dialog.stall');
  if (!p) return open?.close();
  if (open) return;
  const [title, body, ok] = p.kind === 'sideload'
    ? [...sideloadStall(p), 'Stop the sideload']
    : ['Flash looks stuck', `The flash has been running for ${p.secs} seconds; it normally takes a few. Check the phone's screen.

Stopping it can leave the partition half written: you then restart the phone into the bootloader and run the step again.`, 'Stop the flash'];
  if (await ask(title, body, { ok, cancel: 'Keep waiting', cls: 'stall', focusCancel: true })) tb.cancel();
});
tb.onProgress((p) => {
  $('progress').hidden = !p;
  if (!p) return;
  const pct = p.total ? (p.done / p.total) * 100 : 0;
  $('fill').style.width = pct + '%';
  // A download reports bytes; `adb sideload` reports a percentage with total 100.
  const amount = p.percent
    ? `${p.done}%`
    : `${(p.done / 1e6).toFixed(0)} / ${p.total ? (p.total / 1e6).toFixed(0) : '?'} MB`;
  $('ptext').textContent = `${p.label}  ${amount}`;
});

$('refresh').onclick = () => {
  refresh();
  loadBuilds();
};
$('autorun').onclick = autorun;
$('latest').onclick = async () => {
  const r = await call('pickBuild', { build: '' });
  if (r) {
    $('build').value = '';
    loadBuilds();
  }
  if (r?.ok) note(describeBuild(r.result), r.result.majorChange ? 'err' : 'ok');
};
$('cancel').onclick = () => {
  cancelPressed = true;
  tb.cancel();
};
$('clear').onclick = () => ($('log').textContent = '');
$('openRoot').onclick = () => tb.openRoot();
$('runScript').onclick = () => tb.runScript();
document.querySelectorAll('[data-reboot]').forEach((b) => {
  b.onclick = async () => (await ask('Reboot', `Reboot to ${b.dataset.reboot}?`)) && call('reboot', { to: b.dataset.reboot });
});
$('custom').onsubmit = (e) => {
  e.preventDefault();
  const line = $('line').value.trim();
  if (line) call('custom', { line });
};

// Optional prune section: deletes downloaded builds outside the dates to keep, never the build picked in step 1.
const pruneRange = () => ({ from: $('pruneFrom').value, to: $('pruneTo').value });

async function pruneCheck() {
  const r = await call('pruneScan', pruneRange());
  if (!r) return;
  const out = $('pruneResult');
  if (!r.ok) {
    out.textContent = '✖ ' + r.error;
    $('pruneDelete').disabled = true;
    return;
  }
  const { files, bytes, kept } = r.result;
  $('pruneDelete').disabled = files.length === 0;
  if (!files.length) {
    out.textContent = `Nothing to delete. ${kept} build item(s) kept.`;
    return;
  }
  const lines = files.map((f) => `• ${f.name} (${(f.size / 1e9).toFixed(2)} GB)`);
  out.textContent = `Delete ${files.length} item(s), ${(bytes / 1e9).toFixed(2)} GB:\n${lines.join('\n')}\nKeep ${kept} item(s).`;
}

async function pruneDelete() {
  const { from, to } = pruneRange();
  const range = `${from || 'the first build'} to ${to || 'now'}`;
  if (!(await ask('Prune builds', `Delete every downloaded build outside ${range}? This cannot be undone.`, { ok: 'Delete' }))) return;
  const r = await call('pruneRun', { from, to });
  if (!r) return;
  const out = $('pruneResult');
  $('pruneDelete').disabled = true;
  if (!r.ok) { out.textContent = '✖ ' + r.error; return; }
  const { deleted, bytes, failed } = r.result;
  out.textContent = `Deleted ${deleted} item(s), ${(bytes / 1e9).toFixed(2)} GB.` + (failed ? ` ${failed} failed: see the log.` : '');
}

$('pruneCheck').onclick = pruneCheck;
$('pruneDelete').onclick = pruneDelete;

renderSteps();
renderAdvanced();
STEPS.forEach((s, i) => $('from').append(new Option(`${i + 1}. ${s.title}`, i)));
renderSettings();
refresh();
loadBuilds();
