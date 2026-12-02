// รันในหน้า youtube.com: อ่าน challenge ของ BotGuard จากหน้าแรก แล้วสร้างตัว mint โทเค็น
// วิธีเรียก BotGuard, GenerateIT และ looseJson ดัดแปลงจาก bgutils-js
// (MIT, Copyright (c) 2024 LuanRT, ดู vendor/licenses/bgutils-js-MIT.txt)
async function createMinter() {
  const REQUEST_KEY = 'O43z0dpjhgX20SCx4KAo';
  const API_KEY = 'AIzaSyDyT5W0Jh49F30Pqqtyfdf7pDLFKLJoAnw';
  const looseJson = (text) => {
    let json = text.replace(/\\x([0-9A-Fa-f]{2})/g, (_m, hex) => String.fromCharCode(parseInt(hex, 16)))
      .replace(/,\s*([\]}])/g, '$1')
      .replace(/'((?:[^'\\]|\\[\s\S])*)'/g, (_m, inner) => JSON.stringify(inner.replace(/\\'/g, '\'')))
      .replace(/([{,]\s*)([a-zA-Z0-9_$]+)\s*:/g, '$1"$2":');
    const data = JSON.parse(json);
    for (const key in data) {
      if (typeof data[key] === 'string' && /^\s*[{[]/.test(data[key])) {
        try { data[key] = JSON.parse(data[key]); } catch {}
      }
    }
    return data;
  };
  const toBytes = (b64) => Uint8Array.from(atob(b64.replace(/[-_.]/g, (c) => ({ '-': '+', _: '/', '.': '=' })[c])),
    (c) => c.charCodeAt(0));
  const toWebsafe = (bytes) => btoa(String.fromCharCode(...bytes)).replace(/\+/g, '-').replace(/\//g, '_');
  const timeout = (ms, what) => new Promise((_r, reject) => setTimeout(() => reject(new Error(`${what} timed out`)), ms));

  // หน้าแรกของ YouTube ฝัง challenge ไว้ใน window.ytAtN(...) และ BotGuard อ่าน yt.config_ ของหน้าเดียวกัน
  const html = await (await fetch('/', { credentials: 'include' })).text();
  const cfg = html.match(/ytcfg\.set\s*\(\s*({.+?})\s*\)\s*;/s);
  if (cfg) window.yt = { config_: JSON.parse(cfg[1]) };
  const att = html.match(/window\.ytAtN\(\s*({[\s\S]*?})\s*\)/);
  const challenge = att ? looseJson(att[1])?.R?.bgChallenge : null;
  if (!challenge?.program) throw new Error('Could not find a BotGuard challenge on the YouTube homepage');

  await new Promise((resolve, reject) => {
    const script = document.createElement('script');
    script.src = 'https:' + challenge.interpreterUrl.privateDoNotAccessOrElseTrustedResourceUrlWrappedValue;
    script.onload = resolve;
    script.onerror = () => reject(new Error('Could not load the BotGuard interpreter'));
    document.documentElement.append(script);
  });
  const vm = window[challenge.globalName];
  if (!vm?.a) throw new Error('BotGuard is unavailable');
  const noop = () => {};
  const snapshot = await Promise.race([
    new Promise((resolve) => vm.a(challenge.program, (asyncSnapshot) => resolve(asyncSnapshot), true, undefined,
      noop, [[], []], undefined, false, [noop, noop, noop, noop, noop])),
    timeout(10000, 'BotGuard'),
  ]);
  const signals = [];
  const botguardResponse = await Promise.race([
    new Promise((resolve) => snapshot(resolve, [undefined, undefined, signals, undefined])),
    timeout(10000, 'BotGuard snapshot'),
  ]);
  const res = await fetch('https://jnn-pa.googleapis.com/$rpc/google.internal.waa.v1.Waa/GenerateIT', {
    method: 'POST',
    headers: { 'content-type': 'application/json+protobuf', 'x-goog-api-key': API_KEY, 'x-user-agent': 'grpc-web-javascript/0.1' },
    body: JSON.stringify([REQUEST_KEY, botguardResponse]),
  });
  const [integrityToken, ttlSecs] = await res.json();
  if (!integrityToken) throw new Error('Google returned no integrity token');
  if (typeof signals[0] !== 'function') throw new Error('BotGuard returned no minter');
  const mint = await signals[0](toBytes(integrityToken));
  if (typeof mint !== 'function') throw new Error('BotGuard minter is invalid');
  window.__frameportMint = async (binding) => toWebsafe(await mint(new TextEncoder().encode(binding)));
  window.__frameportVisitor = window.yt?.config_?.VISITOR_DATA || '';
  return Date.now() + (ttlSecs || 3600) * 1000;
}
