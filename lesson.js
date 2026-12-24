(() => {
  const panel = document.querySelector('#lesson');
  const input = panel.querySelector('#lesson-input');
  const line = panel.querySelector('#lesson-line');
  const keys = panel.querySelector('#lesson-keys');
  const status = panel.querySelector('#lesson-status');
  const progress = panel.querySelector('#lesson-progress');
  const restart = panel.querySelector('#lesson-restart');
  const starters = 'eniarl';
  const drills = {
    e: 'ear lean nine', n: 'rain lane nine', i: 'air nine rail',
    a: 'rain lane ear', r: 'rain rail rear', l: 'lane nail rail', t: 'tree train late'
  };
  const timings = new Map();
  const misses = new Set();
  let text, focus, position, last, hint;

  function render(message = hint, wrong = false) {
    const prefix = text.slice(0, position);
    if (input.value !== prefix) input.value = prefix;
    if (status.textContent !== message) status.textContent = message;
    input.setAttribute('aria-invalid', String(wrong));
    line.replaceChildren();
    for (const [i, letter] of [...text].entries()) {
      const cell = document.createElement('span');
      cell.textContent = letter;
      if (i < position) cell.className = 'hit';
      else if (i === position) cell.className = wrong ? 'cursor wrong' : 'cursor';
      else if (letter === focus) cell.className = 'target';
      line.append(cell);
    }
  }

  function start(key = '') {
    focus = key;
    text = key ? drills[key] : 'near line real alien';
    position = 0;
    last = null;
    timings.clear();
    misses.clear();
    input.readOnly = false;
    panel.dataset.step = key ? '2' : '1';
    progress.textContent = 'Line ' + panel.dataset.step + ' / 2';
    input.setAttribute('aria-label', 'Type ' + text);
    keys.replaceChildren();
    for (const letter of starters + (key === 't' ? 't' : '')) {
      const cap = document.createElement('kbd');
      cap.textContent = letter;
      if (letter === key) cap.className = 'lesson-key';
      keys.append(cap);
    }
    if (!key) hint = 'Click or tap the words and type them. Your timing shapes the next line.';
    render();
  }

  function finish() {
    if (focus || !timings.size) {
      panel.dataset.step = focus ? 'done' : 'retry';
      input.readOnly = true;
      progress.textContent = focus ? '2 / 2' : '';
      hint = focus ? 'Both lines complete. You practiced “' + focus + '” in every word of the second line.'
        : 'No key timings recorded. Restart and type one letter at a time.';
      render();
      return;
    }

    // One short English sample. As in a fresh Guided lesson, missing
    // timings take priority. The first pass uses the mean for each key.
    const target = 60000 / (35 * 5);
    let next = 't';
    let slowest = target;
    for (const letter of starters) {
      const samples = [...timings].filter(([index]) => text[index] === letter);
      if (!samples.length) {
        hint = 'No timing for “' + letter + '” yet. Try it in each word.';
        start(letter);
        return;
      }
      const average = samples.reduce((sum, [, ms]) => sum + ms, 0) / samples.length;
      if (average > slowest) {
        next = letter;
        slowest = average;
      }
    }
    hint = next === 't'
      ? 'All six letters reached 35 WPM. You unlocked “t”.'
      : '“' + next + '” took the longest. Now it’s in every word.';
    start(next);
  }

  function handleInput(event) {
    if (event.isComposing || input.readOnly) return;
    const value = input.value;
    const prefix = text.slice(0, position);
    if (value === prefix) return;
    const now = performance.now();
    if (value.length < position && prefix.startsWith(value)) {
      while (position > value.length) timings.delete(--position);
      last = now;
      render();
      return;
    }
    if (!value.startsWith(prefix) || value.length !== position + 1 || event.inputType === 'insertFromPaste') {
      last = null;
      render('Type one character at a time.');
      return;
    }
    const expected = text[position];
    const elapsed = last === null ? 0 : now - last;
    last = now;
    if (value[position] !== expected) {
      misses.add(position);
      render(expected === ' ' ? 'Press space to continue.' : 'Type “' + expected + '” to continue.', true);
      return;
    }
    if (position && expected !== ' ' && !misses.has(position) && elapsed >= 40 && elapsed <= 12000) {
      timings.set(position, elapsed);
    }
    position++;
    if (position === text.length) finish();
    else render();
  }

  input.addEventListener('input', handleInput);
  input.addEventListener('compositionend', handleInput);
  input.addEventListener('blur', () => { last = null; });
  input.addEventListener('click', () => input.setSelectionRange(position, position));
  for (const action of ['paste', 'drop']) {
    input.addEventListener(action, event => {
      event.preventDefault();
      if (!input.readOnly) {
        last = null;
        render('Type one character at a time.');
      }
    });
  }
  restart.addEventListener('click', () => {
    start();
    input.focus();
  });
  start();
  panel.hidden = false;
})();
