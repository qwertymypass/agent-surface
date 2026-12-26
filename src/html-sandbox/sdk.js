// Исполняется внутри iframe до разметки агента. Без импортов: вставляется как текст.
(() => {
  const boot = document.getElementById("surface-boot");
  const listeners = new Set();
  /** Правки, которые окно ещё не подтвердило: [номер, патч]. */
  let pending = [];
  let seq = 0;
  let state = JSON.parse(boot.textContent);
  boot.remove();
  document.currentScript.remove();

  const isObject = (v) => typeof v === "object" && v !== null && !Array.isArray(v);
  const merge = (target, patch) => {
    if (!isObject(patch)) return patch;
    const result = isObject(target) ? { ...target } : {};
    for (const [key, value] of Object.entries(patch)) {
      if (value === null) delete result[key];
      else result[key] = merge(result[key], value);
    }
    return result;
  };
  const equal = (a, b) => {
    if (Object.is(a, b)) return true;
    if (typeof a !== "object" || typeof b !== "object" || !a || !b || Array.isArray(a) !== Array.isArray(b)) return false;
    const keys = Object.keys(a);
    return keys.length === Object.keys(b).length && keys.every((k) => k in b && equal(a[k], b[k]));
  };
  // Всё проходит через JSON, чтобы в state не попали Date, undefined и ссылки на объекты страницы.
  const plain = (value) => (value === undefined ? null : JSON.parse(JSON.stringify(value)));
  const post = (message) => parent.postMessage({ surface: 1, ...message }, "*");

  window.surface = Object.freeze({
    get state() {
      return state;
    },
    setState(patch) {
      patch = plain(patch);
      if (!isObject(patch)) throw new TypeError("surface.setState: ожидается объект");
      state = merge(state, patch);
      pending.push([++seq, patch]);
      post({ type: "patch", seq, patch });
    },
    send(payload) {
      post({ type: "submit", payload: plain(payload) });
    },
    onUpdate(callback) {
      listeners.add(callback);
      return () => listeners.delete(callback);
    },
  });

  addEventListener("message", (event) => {
    if (event.source !== parent || event.data?.surface !== 1) return;
    const { tokens, theme, acked } = event.data;
    const root = document.documentElement;
    root.dataset.theme = theme;
    for (const [name, value] of Object.entries(tokens)) root.style.setProperty(name, value);

    pending = pending.filter(([n]) => n > acked);
    const next = pending.reduce((s, [, patch]) => merge(s, patch), event.data.state);
    if (equal(state, next)) return;
    state = next;
    for (const callback of listeners) callback(state);
  });

  // Хоткеи окна работают и тогда, когда фокус внутри песочницы.
  addEventListener("keydown", (event) => {
    if (event.isComposing || event.repeat || event.defaultPrevented) return;
    if (event.key === "Enter" && event.metaKey) post({ type: "submitDefault" });
    else if (event.key === "Escape") post({ type: "close" });
    else return;
    event.preventDefault();
  });

  post({ type: "ready" });
})();
