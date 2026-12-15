import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';

const html = readFileSync(process.env.CHRONOS_DEMO_HTML ?? new URL('../demo/index.html', import.meta.url), 'utf8');
const script = html.match(/<script>([\s\S]*?)<\/script>/)[1];

function demo() {
  const elements = new Map(), timers = new Map();
  let now = 1000, serial = 0;
  const element = key => {
    if (!elements.has(key)) elements.set(key, {style: {}});
    return elements.get(key);
  };
  const context = vm.createContext({
    document: {getElementById: element},
    ...Object.fromEntries(['notice', 'cpu', 'ram', 'rss', 'heavyAvail', 'jobSummary', 'jobRows'].map(k => [k, element(k)])),
    crypto: {randomUUID: () => `job-${++serial}`},
    Date: {now: () => now},
    setTimeout(fn, delay) {
      const id = ++serial;
      timers.set(id, {fn, due: now + delay});
      return id;
    },
    clearTimeout: id => timers.delete(id),
    setInterval() {}, // Cosmetic host metrics are not part of scheduling.
  });
  const run = expression => vm.runInContext(expression, context);
  run(script);
  function advance(ms) {
    const target = now + ms;
    for (;;) {
      const next = [...timers].sort((a, b) => a[1].due - b[1].due)[0];
      if (!next || next[1].due > target) break;
      timers.delete(next[0]);
      now = next[1].due;
      next[1].fn();
    }
    now = target;
  }
  return {run, advance, timers, element};
}

test('limits waiting jobs, times them out, and leaves no orphan timers', () => {
  const {run, advance, timers, element} = demo();
  run("for (let i=0;i<40;i++) launch('heavy', 'fixture', 30000, 1, false)");
  assert.equal(run("jobs.filter(j=>j.state==='running').length"), 1);
  assert.equal(run("jobs.filter(j=>j.state==='queued').length"), 8);
  assert.match(element('notice').textContent, /queue full/i);
  advance(15000);
  assert.equal(run("jobs.filter(j=>j.state==='queued').length"), 0);
  assert.equal(run("jobs.filter(j=>j.error==='queue deadline exceeded').length"), 8);
  advance(15000);
  assert.equal(timers.size, 0);
});

test('cancel and completion promote FIFO; each job finishes at most once', () => {
  const {run, advance, timers} = demo();
  run("for (const label of ['a','b','c','d']) launch('heavy', label, 1000, 1, false)");
  run("cancelJob(jobs.find(j=>j.label==='b').id); cancelJob(jobs.find(j=>j.label==='a').id)");
  assert.equal(run("jobs.find(j=>j.state==='running').label"), 'c');
  advance(1000);
  assert.equal(run("jobs.find(j=>j.state==='running').label"), 'd');
  advance(1000);
  assert.equal(run('cancelled'), 2);
  assert.equal(run('completed'), 6); // Four seeded showcase completions.
  assert.equal(timers.size, 0);
});

test('independent classes keep their slots and terminal history remains bounded', () => {
  const {run, advance, timers, element} = demo();
  run("launch('heavy','hold',30000,1,false); for (let i=0;i<3;i++) launch('ingest','ingest',1,1,false)");
  assert.equal(run("jobs.filter(j=>j.cls==='ingest'&&j.state==='running').length"), 2);
  assert.match(element('jobRows').innerHTML, /CANCEL/);
  advance(5);
  for (let i=0;i<40;i++) {
    run("launch('ingest','fixture',1,1,false)");
    advance(1);
  }
  assert.equal(run('jobs.length'), 13); // 12 retained terminals plus active heavy job.
  assert.match(element('jobRows').innerHTML, /hold/);
  assert.equal(timers.size, 1);
});
