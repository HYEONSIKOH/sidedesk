'use strict';

const $ = (id) => document.getElementById(id);
// 윈도우 WebView2 는 창을 만들 때 넣은 스크립트가 문서보다 먼저 돌아 표시가 빠질 수 있어 여기서도 붙인다.
if (/Windows/.test(navigator.userAgent)) document.documentElement.classList.add('win');
const send = (message) => window.ipc.postMessage(JSON.stringify(message));
document.querySelector(".top").addEventListener("mousedown", (event) => {
  if (event.button === 0 && !event.target.closest('.caption')) window.ipc.postMessage("drag");
});
// 윈도우는 시스템 제목 줄을 감추고 머리 막대에 창 단추를 둔다. 머리 막대를 두 번 누르면 최대화.
document.querySelectorAll('.caption-button').forEach((b) =>
  b.addEventListener('click', () => window.ipc.postMessage(`caption:${b.dataset.caption}`)));
document.querySelector('.top').addEventListener('dblclick', (event) => {
  if (document.documentElement.classList.contains('win') && !event.target.closest('.caption')) {
    window.ipc.postMessage('caption:max');
  }
});
let state = null;
// 짝 끊기를 한 번 누른 키. 화면을 다시 그려도 확인 상태를 이어 간다.
let confirming = null;
let confirmTimer = 0;

// 연결 문제 한 줄. 어느 연결인지 알약으로, 까닭은 짧게 나눠 보인다.
// 예: "adb 서버에 접속하지 못함: connection timed out"
function problemRow(text) {
  const kind = text.startsWith('adb') ? '안드로이드 USB'
    : text.startsWith('usbmuxd') ? '아이폰 USB'
    : text.includes('블루투스') ? '블루투스'
    : '연결';
  const cut = text.indexOf(': ');
  const what = cut < 0 ? text : text.slice(0, cut);
  const why = cut < 0 ? null : text.slice(cut + 2);
  return el('div', { class: 'problem-row' },
    el('span', { class: 'problem-kind' }, kind),
    el('span', { class: 'problem-text' }, what, why ? el('span', { class: 'sub' }, why) : null));
}

function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (key === 'class') node.className = value;
    else if (key === 'on') node.addEventListener('click', value);
    else node.setAttribute(key, value);
  }
  for (const child of children) if (child != null) node.append(child);
  return node;
}

const STATUS = {
  connected: ['ok', '연결됨'],
  lost: ['bad', '끊김'],
  refused: ['bad', '거절됨'],
  idle: ['idle', 'USB 연결 안 됨'],
  blocked: ['bad', '연결 불가'],
  waiting: ['idle', '연결 대기'],
  pairing: ['idle', '등록 중'],
};

// 긴 기기 ID 는 칸 너비에서 ... 으로 자르고, 마우스를 올리면 전체를 보인다.
function clip(text) {
  return el('span', { class: 'clip', title: text }, text);
}

function pill(status, reason) {
  const [tone, label] = STATUS[status] || STATUS.idle;
  return el('span', {}, el('span', { class: `pill ${tone}` }, label), reason ? el('span', { class: 'reason' }, reason) : null);
}

function show(page) {
  document.querySelectorAll('.menu-item').forEach((b) => b.classList.toggle('on', b.dataset.page === page));
  document.querySelectorAll('.page').forEach((p) => p.classList.toggle('on', p.id === page));
}

function forget(phone) {
  clearTimeout(confirmTimer);
  if (confirming !== phone.key) {
    confirming = phone.key;
    confirmTimer = setTimeout(() => { confirming = null; render(state); }, 4000);
  } else {
    confirming = null;
    send({ forget: phone.key });
  }
  render(state);
}

// 임시: 안드로이드 기기에 앱을 adb 로 깐다. 붙어 있지 않을 때만 보인다.
// 폰 앱이 없다고 확인된 기기만(app === false).
function installButton(serial, installing, app) {
  if (!state.canInstall || !serial || app !== false) return null;
  const b = el('button', { class: 'button outline', on: () => send({ install: serial }) }, installing ? '설치 중' : '앱 설치 및 등록');
  b.disabled = installing;
  return b;
}

function render(next) {
  state = next;
  const busy = Boolean(state.pairing);

  const registered = state.paired.map((phone) => el('tr', {},
    el('td', {}, phone.name || '이름 없음'),
    el('td', { class: 'mono' }, clip(phone.serial || '-')),
    el('td', { class: 'nowrap' }, phone.appVersion || '-'),
    el('td', { class: 'nowrap' }, phone.link || '-'),
    el('td', {}, pill(phone.status, phone.reason)),
    el('td', { class: 'end' }, el('div', { class: 'row-actions' },
      installButton(phone.android, phone.installing, phone.app),
      appUpdate(phone),
      el('button', { class: 'button danger', on: () => forget(phone) },
        confirming === phone.key ? '한 번 더 누르면 해제' : '등록 해제'))),
  ));
  // 폰 앱 보내기: 보내는 중이면 진행률, 끝났으면 결과, PC 가 더 새 폰 앱을 가졌으면 단추
  function appUpdate(phone) {
    const progress = phone.appSend;
    if (progress && progress.step === 'sending') return el('span', { class: 'sub' }, `폰 앱 보내는 중 ${progress.percent}%`);
    // 아직 새 판이 아니면(설치 전) 결과 안내와 함께 다시 보낼 단추를 둔다. 설치되면 둘 다 사라진다.
    if (!phone.appUpdate || !phone.phoneId) return null;
    const note = !progress ? null
      : progress.step === 'done' ? el('span', { class: 'sub' }, '폰에서 설치를 누르세요')
        : el('span', { class: 'sub' }, `보내지 못함: ${progress.reason}`);
    const button = el('button', { class: 'button', on: () => send({ 'send-app': phone.phoneId }) }, note ? '다시 보내기' : '앱 업데이트');
    button.title = `폰 앱 ${phone.appVersion || ''} 을 새 판으로 바꿉니다`;
    return note ? el('span', {}, note, button) : button;
  }
  const fresh = state.attached.filter((phone) => !phone.paired).map((phone) => {
    const install = phone.android ? installButton(phone.id, phone.installing, phone.app) : null;
    // 앱이 없으면 등록할 수 없으니 설치만 보인다.
    const pair = install ? null : el('button', { class: 'button primary', on: () => send({ pair: phone.id }) }, '등록');
    if (pair) pair.disabled = busy || phone.status === 'blocked';
    return el('tr', {},
      el('td', {}, phone.name),
      el('td', { class: 'mono' }, clip(phone.link === 'USB' ? phone.id : '-')),
      el('td', { class: 'nowrap' }, '-'),
      el('td', { class: 'nowrap' }, phone.link),
      el('td', {}, pill(phone.status, phone.reason)),
      el('td', { class: 'end' }, el('div', { class: 'row-actions' },
        install, pair)),
    );
  });
  $('device-rows').replaceChildren(...registered, ...fresh);
  $('device-empty').hidden = registered.length + fresh.length > 0;

  const problems = state.problems || [];
  $('problems').replaceChildren(...problems.map(problemRow));
  $('problems-label').hidden = problems.length === 0;
  $('problems-row').hidden = problems.length === 0;

  const notice = $('notice');
  notice.hidden = !state.notice;
  notice.textContent = state.notice ? state.notice.text : '';
  notice.classList.toggle('calm', Boolean(state.notice && state.notice.good));

  renderWeather(state.weather);
  renderClaude(state.claudeAnswers);

  $('computer-name').textContent = state.computer.name;
  $('version').textContent = state.computer.version;
  renderUpdate(state.update);
  $('fingerprint').textContent = state.computer.fingerprint;

  $('pairing').hidden = !busy;
  if (busy) {
    $('pairing-phone').textContent = `${state.pairing.name}을(를) 등록합니다.`;
    const { code, waiting } = state.pairing;
    $('pairing-code').textContent = code ? `${code.slice(0, 3)} ${code.slice(3)}` : '··· ···';
    $('pairing-question').textContent = !code
      ? '기기에서 SideDesk 앱을 열어 두세요. 번호를 기다리는 중입니다.'
      : waiting ? '기기에서 등록을 누르길 기다리는 중입니다.' : '기기에 표시된 번호와 같으면 등록을 누르세요.';
    $('pairing-yes').disabled = !code || waiting;
    $('pairing-no').disabled = !code || waiting;
  }
}

let lastChecked = null;
let lastUpdateStep = null;
// 확인이 너무 빨리 끝나도 "확인하는 중"을 1초는 보인 뒤 결과를 그린다.
const CHECK_SHOW_MS = 1000;
let checkingSince = 0;
let heldUpdate = null;
let heldTimer = null;
function renderUpdate(update) {
  const step = update && update.step;
  if (step === 'checking') {
    if (!checkingSince) checkingSince = Date.now();
    clearTimeout(heldTimer);
    heldTimer = null;
    heldUpdate = null;
  } else if (checkingSince) {
    const wait = CHECK_SHOW_MS - (Date.now() - checkingSince);
    if (wait > 0) {
      heldUpdate = update;
      if (!heldTimer) {
        heldTimer = setTimeout(() => {
          heldTimer = null;
          checkingSince = 0;
          drawUpdate(heldUpdate);
        }, wait);
      }
      return;
    }
    checkingSince = 0;
  }
  drawUpdate(update);
}

function drawUpdate(update) {
  const shown = Boolean(update);
  $('update-label').hidden = !shown;
  $('update-row').hidden = !shown;
  if (!shown) return;
  const { step, version, reason } = update;
  const text = {
    unknown: '아직 확인하지 않았습니다',
    checking: '확인하는 중',
    latest: '최신 버전입니다',
    available: `새 버전 ${version} 을 받을 수 있습니다`,
    installing: `${version} 을 받아 설치하는 중`,
    failed: version ? `${version} 설치에 실패했습니다` : '확인하지 못했습니다',
  }[step] || '';
  $('update-text').textContent = text;
  $('update-spin').hidden = step !== 'checking' && step !== 'installing';
  $('update-beta').disabled = step === 'checking' || step === 'installing';
  if ((step === 'latest' || step === 'available') && lastUpdateStep === 'checking') {
    lastChecked = new Date();
  }
  lastUpdateStep = step;
  const when = lastChecked
    ? `마지막 확인 ${lastChecked.toLocaleTimeString('ko-KR', { hour: 'numeric', minute: '2-digit' })}, 한 시간마다 자동으로 확인합니다`
    : '한 시간마다 자동으로 확인합니다';
  $('update-when').textContent = when;
  $('update-check').disabled = step === 'checking' || step === 'installing';
  const canInstall = step === 'available' || (step === 'failed' && Boolean(version));
  $('update-install').hidden = !canInstall;
  $('update-install').textContent = step === 'failed' ? '다시 시도' : '업데이트';
  $('update-reason').hidden = !reason;
  $('update-reason').textContent = reason || '';
  $('update-beta').setAttribute('aria-checked', String(Boolean(update.beta)));
}

function renderClaude(on) {
  const shown = on === true || on === false;
  $('claude-label').hidden = !shown;
  $('claude-row').hidden = !shown;
  document.querySelectorAll('.segment [data-claude]').forEach((b) => {
    const picked = b.dataset.claude === String(on);
    b.classList.toggle('on', picked);
    b.setAttribute('aria-checked', String(picked));
  });
}

function renderWeather(weather) {
  const on = Boolean(weather && weather.supported);
  $('weather-choice').disabled = !on;
  $('weather-hint').hidden = !on;
  $('weather-off').hidden = on;
  if (on) $('weather-choice').value = weather.choice;
  const kma = on && weather.choice === 'kma';
  $('kma-empty').hidden = !kma || weather.has_key;
  $('kma-saved').hidden = !kma || !weather.has_key;
  if (!kma) { $('kma-result').hidden = true; return; }
  $('kma-hint').value = weather.has_key ? `${weather.key_hint || ''}${'*'.repeat(12)}` : '';
  $('kma-put').disabled = weather.checking;
  $('kma-put').textContent = weather.checking ? '확인하는 중' : '넣기';
  const result = $('kma-result');
  result.hidden = !weather.result;
  result.textContent = weather.result ? weather.result.text : '';
  result.classList.toggle('bad', Boolean(weather.result && !weather.result.good));
}

document.querySelectorAll('.menu-item').forEach((b) => b.addEventListener('click', () => show(b.dataset.page)));
$('update-check').addEventListener('click', () => send({ 'update-check': true }));
$('update-install').addEventListener('click', () => send({ 'update-install': true }));
$('update-beta').addEventListener('click', (event) =>
  send({ 'update-beta': event.currentTarget.getAttribute('aria-checked') !== 'true' }));
document.querySelectorAll('.segment [data-claude]').forEach((b) =>
  b.addEventListener('click', () => send({ 'claude-answers': b.dataset.claude === 'true' })));
$('weather-choice').addEventListener('change', (event) => send({ weather: event.target.value }));
// 키는 보낸 뒤 칸을 비우고 어디에도 남기지 않는다.
$('kma-put').addEventListener('click', () => {
  const input = $('kma-key');
  const value = input.value.trim();
  input.value = '';
  if (value) send({ 'kma-key': value });
});
$('kma-clear').addEventListener('click', () => send({ 'kma-key-clear': '' }));
$('pairing-yes').addEventListener('click', () => send({ answer: true }));
$('pairing-no').addEventListener('click', () => send({ answer: false }));
const systemDark = window.matchMedia('(prefers-color-scheme: dark)');
function showMode() {
  const root = document.documentElement;
  const current = root.dataset.mode || 'auto';
  root.dataset.theme = current === 'auto' ? (systemDark.matches ? 'dark' : 'light') : current;
  document.querySelectorAll('.segment [data-mode]').forEach((b) => {
    const on = b.dataset.mode === current;
    b.classList.toggle('on', on);
    b.setAttribute('aria-checked', String(on));
  });
}
document.querySelectorAll('.segment [data-mode]').forEach((b) =>
  b.addEventListener('click', () => window.ipc.postMessage(`mode:${b.dataset.mode}`)));
systemDark.addEventListener('change', showMode);
showMode();
show('phones');
send({ ready: true });

// 단축키 칸. 화면에 넣는 글자는 모두 textContent 로만.
// 폰과 같은 선 그림(100 칸 기준). 정해 둔 글자만 넣으므로 innerHTML 로 그린다.
const ICON_GLYPH = {
  terminal: '<path d="M20 30 42 50 20 70M50 72H80"/>',
  folder: '<path d="M14 30H40L48 38H86V76H14Z"/>',
  code: '<path d="M36 30 16 50 36 70M64 30 84 50 64 70"/>',
  browser: '<circle cx="50" cy="50" r="34"/><ellipse cx="50" cy="50" rx="15.3" ry="34"/><path d="M16 50H84"/>',
  calculator: '<rect x="24" y="14" width="52" height="72" rx="10"/><rect x="34" y="24" width="32" height="14" rx="3"/><g class="dot"><circle cx="40" cy="54" r="5.6"/><circle cx="60" cy="54" r="5.6"/><circle cx="40" cy="72" r="5.6"/><circle cx="60" cy="72" r="5.6"/></g>',
  settings: '<path d="M16 30H84M16 50H84M16 70H84"/><g class="dot"><circle cx="35" cy="30" r="10.4"/><circle cx="65" cy="50" r="10.4"/><circle cx="45" cy="70" r="10.4"/></g>',
  activity: '<path d="M12 52H32L42 30 56 72 66 52H88"/>',
  music: '<path d="M40 66V24L76 18V60"/><circle cx="32" cy="68" r="9"/><circle cx="68" cy="62" r="9"/>',
  volume: '<path d="M16 40H30L48 24V76L30 60H16Z"/><path d="M65.1 40.1A10 14 0 0 1 65.1 59.9M75.6 30.1A18 26 0 0 1 75.6 69.9"/>',
  dnd: '<path d="M48.5 20A30 30 0 1 0 77.7 61.6A25.5 25.5 0 0 1 48.5 20Z"/>',
  lock: '<rect x="24" y="44" width="52" height="40" rx="10"/><path d="M33 44V43A17 25 0 0 1 67 43V44"/>',
  file: '<path d="M26 14H58L76 32V86H26Z"/>',
  star: '<path d="M50.0 17.0 58.8 40.9 84.2 41.9 64.3 57.6 71.2 82.1 50.0 68.0 28.8 82.1 35.7 57.6 15.8 41.9 41.2 40.9Z"/>',
  bolt: '<path d="M56 12 28 54H50L44 88 72 44H50Z"/>',
};

function glyph(icon) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 100 100');
  svg.setAttribute('aria-hidden', 'true');
  svg.innerHTML = ICON_GLYPH[icon] || ICON_GLYPH.star;
  return svg;
}

// 버튼 안 작은 그림(24 칸 기준)
const TOOL = {
  up: '<path d="M12 18V6M6.5 11.5 12 6l5.5 5.5"/>',
  down: '<path d="M12 6v12M6.5 12.5 12 18l5.5-5.5"/>',
  edit: '<path d="M4.5 19.5h4l10-10a2.8 2.8 0 0 0-4-4l-10 10z"/><path d="m13 7 4 4"/>',
  remove: '<path d="M4.5 7h15M9.5 7V4.5h5V7M6.5 7l1 12.5h9l1-12.5M10.5 11v5M13.5 11v5"/>',
};

function tool(name, label, onClick, extra = '') {
  const b = el('button', { class: 'tool' + extra, title: label, 'aria-label': label, on: onClick });
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  svg.innerHTML = TOOL[name];
  b.append(svg);
  return b;
}

const KIND_TEXT = { app: '앱 열기', open: '파일 열기', url: '주소 열기', keys: '키 조합', system: '시스템' };
const COLOR_VALUE = {
  slate: '#4F7090', green: '#6C8A6E', purple: '#8A7AA8', orange: '#A8805A', teal: '#5E8A94',
  gray: '#747C88', olive: '#7A8F5E', rose: '#A86A7C', sand: '#E0B95C', sky: '#7FA2D9',
};
let shortcutState = null;
let shortcutConfirm = null;
const box = { saving: false, id: null, kind: 'app', icon: 'star', color: 'gray', combo: null, path: '', bundle: '', label: '' };

function chip(icon, color) {
  const node = el('span', { class: 'chip' }, glyph(icon));
  node.style.background = COLOR_VALUE[color] || COLOR_VALUE.gray;
  return node;
}

function comboText(combo) {
  if (!combo) return '';
  const key = combo.code.replace(/^Key|^Digit/, '');
  if (document.documentElement.classList.contains('mac')) {
    const marks = (combo.control ? '⌃' : '') + (combo.option ? '⌥' : '') + (combo.shift ? '⇧' : '') + (combo.command ? '⌘' : '');
    return marks + key;
  }
  // 윈도우는 글자로(command 는 Win 키)
  const names = [combo.control && 'Ctrl', combo.option && 'Alt', combo.shift && 'Shift', combo.command && 'Win'].filter(Boolean);
  return [...names, key].join('+');
}

function renderShortcuts(next) {
  shortcutState = next;
  // 윈도우: 방해 금지는 고를 수 없고, 폴더는 따로 고른다.
  const focusOption = $('sb-system').querySelector('option[value="focus"]');
  focusOption.hidden = focusOption.disabled = next.focusSupported === false;
  $('sb-pick-folder').hidden = !next.folderPick;
  const rows = next.items.map((item, index) => {
    const asking = shortcutConfirm === item.id;
    const remove = asking
      ? el('button', { class: 'button red small', on: () => { shortcutConfirm = null; send({ 'shortcut-remove': item.id }); } }, '지우기')
      : tool('remove', '지우기', () => { shortcutConfirm = item.id; renderShortcuts(shortcutState); }, ' risky');
    const cancel = asking ? el('button', { class: 'button quiet small', on: () => { shortcutConfirm = null; renderShortcuts(shortcutState); } }, '취소') : null;
    const up = tool('up', '위로', () => send({ 'shortcut-move': { id: item.id, step: -1 } }));
    const down = tool('down', '아래로', () => send({ 'shortcut-move': { id: item.id, step: 1 } }));
    up.disabled = index === 0;
    down.disabled = index === next.items.length - 1;
    const edit = tool('edit', '고치기', () => send({ 'shortcut-detail': item.id }));
    const summary = el('td', { class: 'what' }, el('span', { class: 'kind-tag' }, KIND_TEXT[item.kind] || ''), el('span', { class: 'summary' }, item.summary || '-'));
    if (item.problem) summary.append(el('span', { class: 'problem' }, item.problem));
    return el('tr', { class: asking ? 'asking' : '' },
      el('td', { class: 'num' }, String(index + 1)),
      el('td', {}, el('div', { class: 'who' }, chip(item.icon, item.color), el('span', {}, item.name || '이름 없음'))),
      summary,
      el('td', { class: 'end' }, el('div', { class: 'tools' }, ...(asking ? [cancel, remove] : [up, down, edit, remove]))));
  });
  $('shortcut-rows').replaceChildren(...rows);
  $('shortcut-empty').hidden = rows.length > 0;
  $('shortcut-notice').hidden = !next.notice;
  $('shortcut-notice').textContent = next.notice || '';
  $('shortcut-keys').hidden = !next.needsKeys || next.keysAllowed;
  const message = $('shortcut-message');
  message.hidden = !next.message;
  message.textContent = next.message ? next.message.text : '';
  message.classList.toggle('calm', Boolean(next.message && next.message.good));
  // 저장을 누른 뒤 온 답일 때만 상자를 닫거나 까닭을 보인다.
  if (box.saving && next.message) {
    box.saving = false;
    if (next.message.good) closeBox(); else showError(next.message.text);
  }
  fillChoices();
  if (next.picked) {
    box.path = next.picked;
    $('sb-path').textContent = next.picked;
    $('sb-path-name').textContent = next.picked.split('/').pop();
  }
  if (next.detail) openBox(next.detail);
}

function fillChoices() {
  const state = shortcutState || {};
  $('sb-app-loading').hidden = Boolean(state.apps);
  const find = $('sb-app-find').value.trim().toLowerCase();
  const apps = (state.apps || []).filter((app) => !find || app.name.toLowerCase().includes(find));
  const app = $('sb-app');
  app.replaceChildren(...apps.map((a) => { const o = el('option', { value: a.bundle }, a.name); o.selected = a.bundle === box.bundle; return o; }));
  for (const id of ['sb-focus-on', 'sb-focus-off']) {
    const keep = $(id).value;
    $(id).replaceChildren(...(state.focus || []).map((name) => el('option', { value: name }, name)));
    if (keep) $(id).value = keep;
  }
}

function showKind() {
  box.kind = $('sb-kind').value;
  document.querySelectorAll('#shortcut-box .kind').forEach((k) => { k.hidden = k.dataset.kind !== box.kind; });
  $('sb-focus').hidden = !(box.kind === 'system' && $('sb-system').value === 'focus');
}

function swatches() {
  $('sb-icons').replaceChildren(...Object.keys(ICON_GLYPH).map((icon) => {
    const b = el('button', { class: 'swatch' + (box.icon === icon ? ' on' : ''), title: icon, on: () => { box.icon = icon; swatches(); } }, glyph(icon));
    b.style.background = COLOR_VALUE[box.color];
    return b;
  }));
  $('sb-colors').replaceChildren(...Object.keys(COLOR_VALUE).map((color) => {
    const b = el('button', { class: 'swatch' + (box.color === color ? ' on' : ''), title: color, on: () => { box.color = color; swatches(); } });
    b.style.background = COLOR_VALUE[color];
    return b;
  }));
}

function showError(text) {
  $('sb-error').hidden = !text;
  $('sb-error').textContent = text || '';
}

function openBox(detail) {
  Object.assign(box, { saving: false, id: null, kind: 'app', icon: 'star', color: 'gray', combo: null, path: '', bundle: '', label: '' });
  $('sb-name').value = '';
  $('sb-url').value = '';
  $('sb-keys').value = '';
  $('sb-path').textContent = '';
  $('sb-path-name').textContent = '';
  $('sb-system').value = 'mute';
  if (detail) {
    const a = detail.action;
    Object.assign(box, { id: detail.id, kind: a.kind, icon: detail.icon, color: detail.color });
    $('sb-name').value = detail.name;
    if (a.kind === 'app') { box.bundle = a.bundle; box.label = a.label; }
    if (a.kind === 'open') { box.path = a.path; $('sb-path').textContent = a.path; $('sb-path-name').textContent = a.path.split('/').pop(); }
    if (a.kind === 'url') $('sb-url').value = a.url;
    if (a.kind === 'keys') { box.combo = a.combo; $('sb-keys').value = comboText(a.combo); }
    if (a.kind === 'system') {
      $('sb-system').value = a.action.kind;
      if (a.action.kind === 'focus') { $('sb-focus-on').value = a.action.on; $('sb-focus-off').value = a.action.off; }
    }
  }
  $('sb-kind').value = box.kind;
  showError('');
  showKind();
  swatches();
  fillChoices();
  $('shortcut-box').hidden = false;
}

function closeBox() {
  $('shortcut-box').hidden = true;
}

function draftAction() {
  switch (box.kind) {
    case 'app': {
      const option = $('sb-app').selectedOptions[0];
      return option ? { kind: 'app', bundle: option.value, label: option.textContent } : (box.bundle ? { kind: 'app', bundle: box.bundle, label: box.label } : null);
    }
    case 'open': return box.path ? { kind: 'open', path: box.path } : null;
    case 'url': return { kind: 'url', url: $('sb-url').value.trim() };
    case 'keys': return box.combo ? { kind: 'keys', combo: box.combo } : null;
    case 'system': {
      const kind = $('sb-system').value;
      return kind === 'focus' ? { kind: 'system', action: { kind, on: $('sb-focus-on').value, off: $('sb-focus-off').value } } : { kind: 'system', action: { kind } };
    }
  }
  return null;
}

$('shortcut-add').addEventListener('click', () => openBox(null));
$('sb-cancel').addEventListener('click', closeBox);
$('sb-kind').addEventListener('change', showKind);
$('sb-system').addEventListener('change', () => {
  showKind();
  const icon = { mute: 'volume', lock: 'lock', focus: 'dnd' }[$('sb-system').value];
  box.icon = icon;
  swatches();
});
$('sb-app-find').addEventListener('input', fillChoices);
$('sb-app').addEventListener('change', () => {
  const chosen = ((shortcutState && shortcutState.apps) || []).find((a) => a.bundle === $('sb-app').value);
  if (!chosen) return;
  box.bundle = chosen.bundle;
  box.label = chosen.name;
  if (!$('sb-name').value) $('sb-name').value = chosen.name;
  box.icon = chosen.icon;
  box.color = chosen.color;
  swatches();
});
$('sb-pick').addEventListener('click', () => send({ 'shortcut-pick': true }));
$('sb-pick-folder').addEventListener('click', () => send({ 'shortcut-pick-folder': true }));
$('sb-keys').addEventListener('keydown', (event) => {
  event.preventDefault();
  if (['ShiftLeft', 'ShiftRight', 'ControlLeft', 'ControlRight', 'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight'].includes(event.code)) return;
  box.combo = { code: event.code, command: event.metaKey, control: event.ctrlKey, option: event.altKey, shift: event.shiftKey };
  $('sb-keys').value = comboText(box.combo);
});
$('sb-save').addEventListener('click', () => {
  const action = draftAction();
  if (!action) { showError('할 일을 고르세요'); return; }
  if (action.kind === 'url' && !/^https?:\/\/[^\s/?#]+/i.test(action.url)) { showError('http 나 https 로 시작하는 주소만 열 수 있습니다'); return; }
  const draft = { name: $('sb-name').value.trim(), icon: box.icon, color: box.color, action };
  if (box.id !== null) draft.id = box.id;
  showError('');
  box.saving = true;
  send({ 'shortcut-save': draft });
});
$('shortcut-key-settings').addEventListener('click', () => send({ 'shortcut-key-settings': true }));
document.querySelector('[data-page="shortcuts"]').addEventListener('click', () => send({ 'shortcut-open': true }));

// 음악 앱 자동화 권한 안내. 까닭이 있을 때만 보인다.
function renderMusic(next) {
  const problem = next && next.problem;
  $('music-label').hidden = !problem;
  $('music-row').hidden = !problem;
  $('music-problem').textContent = problem || '';
}
$('music-settings').addEventListener('click', () => send({ 'music-settings': true }));
