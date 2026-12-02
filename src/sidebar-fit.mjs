/** Fit the sidebar without relaxing its cards on every live text update. */
export function observeSidebarFit(element) {
  const view = element.ownerDocument.defaultView;
  if (!view) return () => {};

  const maximum = 4;
  let frame = 0;
  let structureChanged = false;
  let lastWidth = element.offsetWidth;
  let lastHeight = element.offsetHeight;
  const overflows = () => element.scrollHeight > element.clientHeight + 1;
  const level = () => Number(element.dataset.fit ?? 0) || 0;
  const setLevel = (next) => {
    if (element.dataset.fit !== String(next)) element.dataset.fit = String(next);
  };
  const tighten = () => {
    let next = level();
    while (overflows() && next < maximum) setLevel(++next);
  };
  const refit = () => {
    setLevel(0);
    tighten();
  };
  const run = () => {
    frame = 0;
    const width = element.offsetWidth;
    const height = element.offsetHeight;
    if (structureChanged || width !== lastWidth || height !== lastHeight) refit();
    else tighten();
    structureChanged = false;
    lastWidth = width;
    lastHeight = height;
  };
  const schedule = () => {
    if (!frame) frame = view.requestAnimationFrame(run);
  };

  refit();
  const resize = new view.ResizeObserver(schedule);
  resize.observe(element);
  const mutation = new view.MutationObserver((records) => {
    // React also replaces text with childList mutations. Only additions/removals of sidebar
    // sections, conversations or council cards may expand the layout again. Text, load badges,
    // countdowns and content within an existing card can tighten it, but never start a relax loop.
    structureChanged ||= records.some((record) => record.type === "childList"
      && (record.target === element
        || record.target.classList?.contains("agent-list")
        || record.target.classList?.contains("conversations"))
      && [...record.addedNodes, ...record.removedNodes].some((node) => node.nodeType === 1));
    schedule();
  });
  mutation.observe(element, { childList: true, subtree: true, characterData: true });
  return () => {
    resize.disconnect();
    mutation.disconnect();
    if (frame) view.cancelAnimationFrame(frame);
  };
}
