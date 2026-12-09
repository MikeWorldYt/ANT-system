// Copies a menu's DOM into plain data and back, so the popup window shows the very nodes the main window built, icons included.
export interface DomTree {
  tag?: string;
  ns?: string;
  attrs?: [string, string, string | null][];
  kids?: DomTree[];
  text?: string;
}

// Handlers never travel as attributes, and a prefixed name outside any namespace cannot be set again.
const portable = (a: Attr) => !a.name.toLowerCase().startsWith("on") && (a.namespaceURI !== null || !a.name.includes(":"));

export function toTree(node: Node): DomTree | null {
  if (node.nodeType === Node.TEXT_NODE) return { text: node.textContent ?? "" };
  if (!(node instanceof Element)) return null;
  return {
    tag: node.localName,
    ns: node.namespaceURI ?? undefined,
    attrs: [...node.attributes].filter(portable).map((a): [string, string, string | null] => [a.name, a.value, a.namespaceURI]),
    kids: [...node.childNodes].map(toTree).filter((t): t is DomTree => t !== null),
  };
}

export function fromTree(t: DomTree): Node {
  if (t.tag === undefined) return document.createTextNode(t.text ?? "");
  const node = t.ns ? document.createElementNS(t.ns, t.tag) : document.createElement(t.tag);
  for (const [name, value, ns] of t.attrs ?? []) node.setAttributeNS(ns, name, value);
  node.append(...(t.kids ?? []).map(fromTree));
  return node;
}
