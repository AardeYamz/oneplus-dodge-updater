/* T.A.K.R. Keybox WebUI. Runs inside the KernelSU-Next manager WebView. */
(function () {
  'use strict';

  var CTL = '/data/adb/modules/takr_keybox/ctl.sh';
  var DATA = '/data/adb/takr_keybox';
  var REPO_URL = 'https://keybox.kowx712.cc';
  var REPO_PATH = '/en';

  var STATE_TEXT = {
    ok: 'OK',
    expiring: 'Expires soon',
    expired: 'Expired',
    revoked: 'Revoked',
    missing: 'No keybox file',
    unreadable: 'Cannot read the keybox'
  };

  var statusBox = document.getElementById('status');
  var candidateBox = document.getElementById('candidate');
  var logBox = document.getElementById('log');
  var overlay = document.getElementById('overlay');
  var loading = document.getElementById('loading');
  var iframe = document.getElementById('repo');
  var buttons = {
    open: document.getElementById('open'),
    check: document.getElementById('check'),
    file: document.getElementById('file-btn'),
    revert: document.getElementById('revert')
  };
  var fileInput = document.getElementById('file');
  var closeBtn = document.getElementById('close');

  var handshakeTimer = null;
  var revertArmed = false;
  var revertTimer = null;
  var cbSeq = 0;
  var status = {};

  function hasBridge() {
    return !!(window.ksu && typeof window.ksu.exec === 'function');
  }

  function setLog(text) {
    logBox.textContent = text;
  }

  function setBusy(busy) {
    buttons.open.disabled = busy;
    buttons.check.disabled = busy;
    buttons.file.disabled = busy;
    buttons.revert.disabled = busy;
  }

  function parseEnv(text) {
    var out = {};
    String(text || '').split(/\r?\n/).forEach(function (line) {
      var i = line.indexOf('=');
      if (i <= 0) return;
      var key = line.slice(0, i).trim();
      var value = line.slice(i + 1).trim();
      out[key] = value;
    });
    return out;
  }

  function execAsync(cmd, timeoutMs) {
    return new Promise(function (resolve, reject) {
      if (!hasBridge()) {
        reject(new Error('The shell bridge is not available. Open the WebUI in the KernelSU-Next manager.'));
        return;
      }
      var name = '__takr_cb_' + (++cbSeq);
      var done = false;
      var timer = setTimeout(function () {
        if (done) return;
        done = true;
        try { delete window[name]; } catch (e) {}
        reject(new Error('The command timed out.'));
      }, timeoutMs || 90000);
      window[name] = function (errno, stdout, stderr) {
        if (done) return;
        done = true;
        clearTimeout(timer);
        try { delete window[name]; } catch (e) {}
        resolve({
          code: Number(errno) || 0,
          stdout: String(stdout || ''),
          stderr: String(stderr || '')
        });
      };
      try {
        window.ksu.exec(cmd, name);
      } catch (e) {
        done = true;
        clearTimeout(timer);
        try { delete window[name]; } catch (e2) {}
        reject(e);
      }
    });
  }

  function addRow(label, value, cls) {
    var row = document.createElement('div');
    row.className = 'row';
    var l = document.createElement('span');
    l.className = 'label';
    l.textContent = label;
    var v = document.createElement('span');
    v.className = 'value' + (cls ? ' ' + cls : '');
    v.textContent = value;
    row.appendChild(l);
    row.appendChild(v);
    statusBox.appendChild(row);
  }

  function formatEpoch(epoch) {
    var n = Number(epoch) || 0;
    if (n <= 0) return 'never';
    try {
      return new Date(n * 1000).toLocaleString();
    } catch (e) {
      return String(n);
    }
  }

  function renderStatus(s) {
    statusBox.textContent = '';
    addRow('State', STATE_TEXT[s.state] || s.state || 'Unknown', 'state-' + (s.state || 'unknown'));
    if (s.serial) addRow('Leaf serial', s.serial, 'mono');
    if (s.expires) {
      var left = s.days_left && s.days_left !== '-1' ? ' (' + s.days_left + ' day(s) left)' : '';
      addRow('Expires (UTC)', s.expires + left);
    }
    if (s.revoked === '1') {
      addRow('Google revocation list', 'On the list (revoked)', 'state-revoked');
    } else if (s.crl_ok === '1') {
      addRow('Google revocation list', 'Not on the list');
    } else {
      addRow('Google revocation list', 'Not checked yet');
    }
    addRow('File', s.keybox_path || '-', 'mono');
    addRow('Last check', formatEpoch(s.checked_at));

    if (s.candidate_id) {
      var text = 'T.A.K.R. #' + s.candidate_id + ' is valid to ' +
        String(s.candidate_expires || '').replace('T', ' ').replace('Z', ' UTC');
      if (s.candidate_manufacturer) text += ' (' + s.candidate_manufacturer + ')';
      if (s.candidate_match === '1') text += ' — matches your phone';
      if (s.candidate_better === '1') {
        text += '. It lasts longer than the active keybox.';
      } else {
        text += '. The active keybox already lasts as long or longer.';
      }
      candidateBox.textContent = text;
    } else if (s.takr_ok === '1') {
      candidateBox.textContent = 'T.A.K.R. has no valid keybox right now (' +
        (s.takr_valid || '0') + ' valid of ' + (s.takr_total || '0') + ' entries).';
    } else {
      candidateBox.textContent = 'T.A.K.R. not checked yet. Tap "Check now".';
    }
  }

  function refreshStatus() {
    if (!hasBridge()) return;
    var out;
    try {
      out = window.ksu.exec('sh ' + CTL + ' status');
    } catch (e) {
      setLog('Cannot read the status: ' + e.message);
      return;
    }
    status = parseEnv(out);
    renderStatus(status);
  }

  function toBase64(text) {
    var bytes = new TextEncoder().encode(text);
    var bin = '';
    var chunk = 0x8000;
    for (var i = 0; i < bytes.length; i += chunk) {
      bin += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
    }
    return btoa(bin);
  }

  function installXml(xml, source) {
    if (!xml || !xml.trim()) {
      setLog('The keybox file is empty.');
      return Promise.resolve();
    }
    if (xml.length > 80000) {
      setLog('The file is too large for a keybox.');
      return Promise.resolve();
    }
    setBusy(true);
    setLog('Installing the keybox from ' + source + '...');
    var b64 = toBase64(xml);
    var cmd = "mkdir -p " + DATA + " && printf '%s' '" + b64 + "' | base64 -d > " + DATA +
      "/pending.xml && sh " + CTL + " install " + DATA + "/pending.xml; rc=$?; rm -f " + DATA +
      "/pending.xml; exit $rc";
    return execAsync(cmd, 90000).then(function (r) {
      var d = parseEnv(r.stdout);
      if (d.ok === '1') {
        var msg = 'Installed keybox ' + d.serial + ', expires ' + d.expires + ' UTC.';
        if (d.backup) msg += ' Backup: ' + d.backup + '.';
        if (d.killpi === '1') msg += ' killpi.sh ran.';
        if (d.crl !== 'checked') msg += ' Google revocation list was not checked.';
        setLog(msg + ' Run one kblack check now.');
      } else {
        setLog('Install failed: ' + (d.error || r.stderr || 'unknown error'));
      }
    }).catch(function (e) {
      setLog('Install failed: ' + e.message);
    }).then(function () {
      setBusy(false);
      refreshStatus();
    });
  }

  function checkNow() {
    setBusy(true);
    setLog('Checking the active keybox and T.A.K.R....');
    execAsync('sh ' + CTL + ' check', 120000).then(function (r) {
      if (r.stderr) console.log(r.stderr);
      setLog('Check finished.');
    }).catch(function (e) {
      setLog('Check failed: ' + e.message);
    }).then(function () {
      setBusy(false);
      refreshStatus();
    });
  }

  function stopHandshake() {
    if (handshakeTimer) {
      clearInterval(handshakeTimer);
      handshakeTimer = null;
    }
  }

  function sendHandshake() {
    if (!iframe.contentWindow) return;
    try {
      iframe.contentWindow.postMessage({ type: 'handshake' }, REPO_URL);
    } catch (e) {}
  }

  function startHandshake() {
    stopHandshake();
    sendHandshake();
    handshakeTimer = setInterval(sendHandshake, 500);
  }

  function openRepo() {
    loading.style.display = '';
    overlay.classList.remove('hidden');
    iframe.src = REPO_URL + REPO_PATH;
  }

  function closeRepo() {
    stopHandshake();
    overlay.classList.add('hidden');
    iframe.src = 'about:blank';
  }

  function handleRepoMessage(event) {
    if (event.origin !== REPO_URL) return;
    var msg = event.data || {};
    if (msg.type === 'handshake_ack') {
      stopHandshake();
      return;
    }
    if (msg.type === 'download' && typeof msg.url === 'string') {
      var url;
      try {
        url = new URL(msg.url, REPO_URL);
      } catch (e) {
        setLog('T.A.K.R. sent an invalid download URL.');
        return;
      }
      if (url.origin !== REPO_URL) {
        setLog('T.A.K.R. sent a download URL on an unexpected host.');
        return;
      }
      closeRepo();
      setLog('Downloading the keybox from T.A.K.R....');
      fetch(url.href).then(function (r) {
        if (!r.ok) throw new Error('HTTP ' + r.status);
        return r.text();
      }).then(function (xml) {
        return installXml(xml, 'T.A.K.R.');
      }).catch(function (e) {
        setLog('Download failed: ' + e.message);
      });
      return;
    }
    if (msg.type === 'error') {
      closeRepo();
      setLog('T.A.K.R. could not prepare the download.');
    }
  }

  function revertNow() {
    setBusy(true);
    setLog('Restoring the newest backup...');
    execAsync('sh ' + CTL + ' revert', 60000).then(function (r) {
      var d = parseEnv(r.stdout);
      if (d.ok === '1') {
        setLog('Restored ' + d.restored + (d.killpi === '1' ? ' and ran killpi.sh.' : '.'));
      } else {
        setLog('Revert failed: ' + (d.error || 'unknown error'));
      }
    }).catch(function (e) {
      setLog('Revert failed: ' + e.message);
    }).then(function () {
      setBusy(false);
      refreshStatus();
    });
  }

  function onRevertClick() {
    if (!revertArmed) {
      revertArmed = true;
      buttons.revert.textContent = 'Tap again to revert';
      revertTimer = setTimeout(function () {
        revertArmed = false;
        buttons.revert.textContent = 'Revert backup';
      }, 5000);
      return;
    }
    clearTimeout(revertTimer);
    revertArmed = false;
    buttons.revert.textContent = 'Revert backup';
    revertNow();
  }

  function init() {
    if (!hasBridge()) {
      statusBox.textContent = 'Open this page in the KernelSU-Next manager (module WebUI). The shell bridge is not available here.';
      Object.keys(buttons).forEach(function (k) { buttons[k].disabled = true; });
      return;
    }
    buttons.open.addEventListener('click', openRepo);
    buttons.check.addEventListener('click', checkNow);
    buttons.revert.addEventListener('click', onRevertClick);
    buttons.file.addEventListener('click', function () { fileInput.click(); });
    closeBtn.addEventListener('click', closeRepo);
    fileInput.addEventListener('change', function (e) {
      var f = e.target.files && e.target.files[0];
      if (!f) return;
      f.text().then(function (text) {
        return installXml(text, 'file ' + f.name);
      }).catch(function (err) {
        setLog('Cannot read the file: ' + err.message);
      });
      e.target.value = '';
    });
    iframe.addEventListener('load', function () {
      loading.style.display = 'none';
      if (iframe.src.indexOf(REPO_URL) === 0) startHandshake();
    });
    window.addEventListener('message', handleRepoMessage);
    refreshStatus();
  }

  init();
})();
