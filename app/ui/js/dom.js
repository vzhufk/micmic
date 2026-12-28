// Small element builder and a morph that patches the page in place, so focus,
// open menus and drags survive the 100 ms redraws. Text is only ever set as text.
const SVG = 'http://www.w3.org/2000/svg';
let pressed = false;
addEventListener('pointerdown', () => { pressed = true; }, true);
addEventListener('pointerup', () => { pressed = false; }, true);
addEventListener('pointercancel', () => { pressed = false; }, true);

function dispatch(e) {
  e.currentTarget._on?.[e.type]?.(e);
}

function listen(el, type) {
  el._types ??= new Set();
  if (!el._types.has(type)) {
    el.addEventListener(type, dispatch);
    el._types.add(type);
  }
}

function build(el, attrs, kids) {
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith('on')) {
      (el._on ??= {})[k.slice(2)] = v;
      listen(el, k.slice(2));
    } else if (k === 'checked' || k === 'value') {
      (el._props ??= {})[k] = v;
      el[k] = v;
      el.setAttribute(k === 'value' ? 'value' : 'checked', k === 'value' ? v : '');
    } else el.setAttribute(k, v === true ? '' : v);
  }
  for (const kid of kids.flat(Infinity)) {
    if (kid === null || kid === undefined || kid === false) continue;
    el.append(kid instanceof Node ? kid : document.createTextNode(String(kid)));
  }
  // A select's value only sticks once its options exist.
  if (el._props?.value !== undefined && el.nodeName === 'SELECT') el.value = el._props.value;
  return el;
}

export const h = (tag, attrs, ...kids) => build(document.createElement(tag), attrs, kids);
export const s = (tag, attrs, ...kids) => build(document.createElementNS(SVG, tag), attrs, kids);

function patch(old, neu) {
  if (old.nodeName !== neu.nodeName || old.getAttribute?.('data-key') !== neu.getAttribute?.('data-key')) {
    old.replaceWith(neu);
    return;
  }
  if (old.nodeType === 3) {
    if (old.data !== neu.data) old.data = neu.data;
    return;
  }
  for (const { name } of [...old.attributes]) {
    if (!neu.hasAttribute(name) && !(name === 'open' && old.nodeName === 'DETAILS')) old.removeAttribute(name);
  }
  for (const { name, value } of neu.attributes) {
    if (old.getAttribute(name) !== value) old.setAttribute(name, value);
  }
  old._on = neu._on;
  for (const type of neu._types || []) listen(old, type);
  morph(old, [...neu.childNodes]);
  const p = neu._props;
  if (p) {
    if (p.checked !== undefined && old.checked !== p.checked) old.checked = p.checked;
    if (old.nodeName === 'INPUT' && neu.getAttribute('type') === 'checkbox') old.checked = !!p.checked;
    const dragging = pressed && document.activeElement === old;
    if (p.value !== undefined && !dragging && old.value !== String(p.value)) old.value = p.value;
  } else if (old.nodeName === 'INPUT' && (old.type === 'checkbox' || old.type === 'radio')) old.checked = false;
}

export function morph(parent, kids) {
  const old = [...parent.childNodes];
  kids.forEach((kid, i) => (old[i] ? patch(old[i], kid) : parent.append(kid)));
  old.slice(kids.length).forEach((n) => n.remove());
}
