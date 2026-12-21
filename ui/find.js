// Find in page. Defines window.__rushFind(query, step):
//   step 0 = new search, 1 = next match, -1 = previous, query null = clear.
// Returns JSON {n: matches, i: current (1-based)}. Matches are highlighted
// with the CSS Custom Highlight API when available, so the page's DOM and
// selection are left alone.
(() => {
  if (window.__rushFind) return;
  const HL = !!(window.CSS && CSS.highlights && window.Highlight);
  let ranges = [], cur = -1, lastQ = '', style = null;

  function collect(q) {
    ranges = [];
    if (!q || !document.body) return;
    const needle = q.toLowerCase();
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, {
      acceptNode(n) {
        const p = n.parentElement;
        if (!p || /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|TEXTAREA)$/.test(p.tagName)) return NodeFilter.FILTER_REJECT;
        return NodeFilter.FILTER_ACCEPT;
      },
    });
    for (let n; (n = walker.nextNode()) && ranges.length < 5000;) {
      const text = n.nodeValue.toLowerCase();
      for (let i = text.indexOf(needle); i !== -1; i = text.indexOf(needle, i + needle.length)) {
        const r = document.createRange();
        r.setStart(n, i);
        r.setEnd(n, i + needle.length);
        if (r.getClientRects().length) ranges.push(r); // skip hidden text
      }
    }
  }

  function paint() {
    if (HL) {
      if (!style) {
        style = document.createElement('style');
        style.textContent = '::highlight(rushrome-find){background:#fde047;color:#111}' +
          '::highlight(rushrome-find-current){background:#fb923c;color:#111}';
        (document.head || document.documentElement).appendChild(style);
      }
      CSS.highlights.set('rushrome-find', new Highlight(...ranges));
      CSS.highlights.set('rushrome-find-current', cur >= 0 ? new Highlight(ranges[cur]) : new Highlight());
    }
    const r = ranges[cur];
    if (!r) return;
    if (!HL) { const s = getSelection(); s.removeAllRanges(); s.addRange(r); }
    const box = r.getBoundingClientRect();
    if (box.top < 80 || box.bottom > innerHeight - 80) {
      r.startContainer.parentElement.scrollIntoView({ block: 'center', inline: 'nearest' });
    }
  }

  window.__rushFind = (q, step) => {
    if (q == null || q === '') {
      ranges = []; cur = -1; lastQ = '';
      if (HL) { CSS.highlights.delete('rushrome-find'); CSS.highlights.delete('rushrome-find-current'); }
      return JSON.stringify({ n: 0, i: 0 });
    }
    if (q !== lastQ || !step) {
      collect(q);
      lastQ = q;
      // Start from the first match in view, like other browsers.
      cur = ranges.length ? Math.max(0, ranges.findIndex(r => r.getBoundingClientRect().bottom >= 0)) : -1;
    } else if (ranges.length) {
      cur = (cur + step + ranges.length) % ranges.length;
    }
    paint();
    return JSON.stringify({ n: ranges.length, i: cur + 1 });
  };
})();
