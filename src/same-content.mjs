// Telling whether a value worked out again holds what it held before.
//
// The chat works several lookups out of the whole conversation: which requests were answered,
// which commands ran, who read which message. A new message makes new lookups that nearly always
// hold exactly what the old ones held. Handing a drawn message the old lookup, whenever nothing
// in it changed, is what lets that message stay as it is instead of being drawn again.

const MAX_DEPTH = 4;

/**
 * Whether `a` and `b` hold the same content. Maps, Sets, arrays and plain objects are compared
 * entry by entry (Maps and Sets by key, whatever their order); functions and everything else,
 * by identity.
 */
export function sameContent(a, b, depth = MAX_DEPTH) {
  if (Object.is(a, b)) return true;
  if (depth <= 0 || typeof a !== "object" || typeof b !== "object" || a === null || b === null) return false;
  if (a instanceof Map) {
    if (!(b instanceof Map) || a.size !== b.size) return false;
    for (const [key, value] of a) {
      if (!b.has(key) || !sameContent(value, b.get(key), depth - 1)) return false;
    }
    return true;
  }
  if (a instanceof Set) {
    if (!(b instanceof Set) || a.size !== b.size) return false;
    for (const value of a) if (!b.has(value)) return false;
    return true;
  }
  if (b instanceof Map || b instanceof Set) return false;
  if (Array.isArray(a)) {
    if (!Array.isArray(b) || a.length !== b.length) return false;
    for (let index = 0; index < a.length; index++) {
      if (!sameContent(a[index], b[index], depth - 1)) return false;
    }
    return true;
  }
  if (Array.isArray(b)) return false;
  const prototype = Object.getPrototypeOf(a);
  if (prototype !== Object.getPrototypeOf(b) || (prototype !== Object.prototype && prototype !== null)) return false;
  const keys = Object.keys(a);
  if (keys.length !== Object.keys(b).length) return false;
  for (const key of keys) {
    if (!Object.prototype.hasOwnProperty.call(b, key) || !sameContent(a[key], b[key], depth - 1)) return false;
  }
  return true;
}

/** `previous` when `next` holds the same content, otherwise `next`. */
export function keepSame(previous, next) {
  return sameContent(previous, next) ? previous : next;
}

/**
 * Whether a drawn row can stay as it is: every property is the same value, or, for the
 * properties named in `byContent`, holds the same content.
 */
export function sameProps(previous, next, byContent = []) {
  const keys = Object.keys(next);
  if (keys.length !== Object.keys(previous).length) return false;
  for (const key of keys) {
    if (Object.is(previous[key], next[key])) continue;
    if (!byContent.includes(key) || !sameContent(previous[key], next[key])) return false;
  }
  return true;
}
