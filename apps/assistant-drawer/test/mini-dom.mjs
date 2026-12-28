/**
 * Mini-DOM de test (Node, zéro dépendance) — implémente strictement le
 * sous-ensemble d'API utilisé par `drawer.ts` :
 * createElement / createTextNode / appendChild / removeChild / textContent /
 * className / setAttribute / getAttribute / hasAttribute / removeAttribute /
 * addEventListener / dispatchEvent / value / checked / disabled / open / style.
 * Aucun innerHTML n'est fourni : un composant qui l'utiliserait échouerait ici.
 */

class TextNode {
  constructor(text) {
    this.nodeType = 3;
    this.textContent = String(text);
    this.parentNode = null;
  }
  get children() {
    return [];
  }
}

export class Element {
  constructor(tag, document) {
    this.nodeType = 1;
    this.tagName = String(tag).toUpperCase();
    this.ownerDocument = document;
    this.children = [];
    this.parentNode = null;
    this._attrs = new Map();
    this._listeners = new Map();
    this.style = {};
    this._value = null;
  }

  get childNodes() {
    return this.children;
  }

  appendChild(child) {
    if (!child) throw new Error("appendChild(null)");
    if (child.parentNode) child.parentNode.removeChild(child);
    child.parentNode = this;
    this.children.push(child);
    return child;
  }

  removeChild(child) {
    const idx = this.children.indexOf(child);
    if (idx < 0) throw new Error("removeChild: introuvable");
    this.children.splice(idx, 1);
    child.parentNode = null;
    return child;
  }

  get textContent() {
    let out = "";
    for (const c of this.children) out += c.textContent;
    return out;
  }

  set textContent(v) {
    for (const c of this.children) c.parentNode = null;
    this.children = [];
    const s = v === null || v === undefined ? "" : String(v);
    if (s.length > 0) this.appendChild(new TextNode(s));
  }

  get className() {
    return this._attrs.get("class") ?? "";
  }
  set className(v) {
    this._attrs.set("class", String(v));
  }

  setAttribute(name, value) {
    this._attrs.set(name, String(value));
    if (name === "value") this._value = String(value);
    if (name === "checked") this._checked = true;
    if (name === "open") this._open = true;
  }

  getAttribute(name) {
    if (this._attrs.has(name)) return this._attrs.get(name);
    return null;
  }

  hasAttribute(name) {
    return this._attrs.has(name);
  }

  removeAttribute(name) {
    this._attrs.delete(name);
    if (name === "checked") this._checked = false;
    if (name === "open") this._open = false;
  }

  get value() {
    if (this._value !== null) return this._value;
    return this._attrs.get("value") ?? "";
  }
  set value(v) {
    this._value = String(v);
    this._attrs.set("value", String(v));
  }

  get checked() {
    return this._checked === true || this._attrs.has("checked");
  }
  set checked(v) {
    this._checked = !!v;
  }

  get disabled() {
    return this._attrs.has("disabled");
  }
  set disabled(v) {
    if (v) this._attrs.set("disabled", "");
    else this._attrs.delete("disabled");
  }

  get open() {
    return this._attrs.has("open");
  }
  set open(v) {
    if (v) this._attrs.set("open", "");
    else this._attrs.delete("open");
  }

  addEventListener(type, fn) {
    let arr = this._listeners.get(type);
    if (!arr) {
      arr = [];
      this._listeners.set(type, arr);
    }
    arr.push(fn);
  }

  dispatchEvent(ev) {
    const event = typeof ev === "string" ? { type: ev } : ev;
    if (!event.target) event.target = this;
    if (!event.preventDefault) event.preventDefault = () => {};
    const arr = this._listeners.get(event.type) ?? [];
    for (const fn of [...arr]) fn(event);
    return true;
  }

  click() {
    this.dispatchEvent({ type: "click", target: this });
  }

  matches(selector) {
    return selector.split(",").some((part) => {
      part = part.trim();
      const m = part.match(/^([a-z]+)?(\.[A-Za-z0-9_-]+)*$/);
      if (!m) throw new Error(`sélecteur non supporté par mini-dom: ${selector}`);
      const tag = m[1];
      if (tag && this.tagName.toLowerCase() !== tag) return false;
      const classes = [...part.matchAll(/\.([A-Za-z0-9_-]+)/g)].map((x) => x[1]);
      const mine = this.className.split(/\s+/).filter(Boolean);
      return classes.every((c) => mine.includes(c));
    });
  }

  querySelectorAll(selector) {
    const out = [];
    const walk = (node) => {
      for (const c of node.children) {
        if (c.nodeType === 1) {
          if (c.matches(selector)) out.push(c);
          walk(c);
        }
      }
    };
    walk(this);
    return out;
  }

  querySelector(selector) {
    return this.querySelectorAll(selector)[0] ?? null;
  }
}

export function installDom() {
  const document = {
    createElement(tag) {
      return new Element(tag, document);
    },
    createTextNode(text) {
      return new TextNode(text);
    },
  };
  // `innerHTML` doit rester absent : toute tentative d'écriture HTML échoue.
  const protoHasInnerHTML = "innerHTML" in Element.prototype;
  globalThis.document = document;
  return { document, protoHasInnerHTML };
}

/** Stockage localStorage factice (Map) pour les tests de clé API. */
export function createMemoryStorage() {
  const map = new Map();
  return {
    getItem(k) {
      return map.has(k) ? map.get(k) : null;
    },
    setItem(k, v) {
      map.set(k, String(v));
    },
    removeItem(k) {
      map.delete(k);
    },
    _dump() {
      return Object.fromEntries(map);
    },
  };
}
