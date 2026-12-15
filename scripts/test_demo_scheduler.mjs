import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';

const html = readFileSync(process.env.CHRONOS_DEMO_HTML ?? new URL('../demo/index.html', import.meta.url), 'utf8');
const script = html.match(/<script>([\s\S]*?)<\/script>/)[1];

function demo() {
  const elements = new Map(), timers = new Map();
  let now = 1000, wallOffset = 0, serial = 0;
  const element = key => {
    if (!elements.has(key)) elements.set(key, {style: {}});
    return elements.get(key);
  };
  const context = vm.createContext({
    document: {getElementById: element},
    ...Object.fromEntries(['notice', 'cpu', 'ram', 'rss', 'heavyAvail', 'jobSummary', 'jobRows'].map(k => [k, element(k)])),
    crypto: {randomUUID: () => `job-${++serial}`},
    Date: {now: () => now + wallOffset},
    performance: {now: () => now},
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
  return {run, advance, timers, element, delayCallbacks: ms => { now += ms; }, shiftWall: ms => { wallOffset += ms; }};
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

test('wall-clock jumps do not expire a live waiter or distort elapsed durations', () => {
  const {run, advance, shiftWall} = demo();
  run("launch('heavy','a',30000,1,false); launch('heavy','b',1000,1,false)");
  advance(10);
  shiftWall(100000);
  run("cancelJob(jobs.find(j=>j.label==='a').id)");
  assert.equal(run("jobs.find(j=>j.label==='b').state"), 'running');
  shiftWall(-300000);
  advance(1000);
  assert.equal(run("jobs.find(j=>j.label==='b').finished-jobs.find(j=>j.label==='b').started"), 1000);
});

test('an exact deadline wins even when its timer callback has not run', () => {
  const {run, delayCallbacks, timers} = demo();
  run("launch('heavy','hold',30000,1,false); launch('heavy','waiting',1000,1,false)");
  delayCallbacks(15000);
  run("cancelJob(jobs.find(j=>j.label==='hold').id)");
  assert.equal(run("jobs.find(j=>j.label==='waiting').error"), 'queue deadline exceeded');
  assert.equal(timers.size, 0);
});

test('seeded workload traces preserve bounded slots, FIFO and terminal uniqueness', () => {
  for (const seed of [1, 5, 23, 55, 127, 65537, 190019, 0x9767ba]) {
    const {run, advance, timers} = demo();
    let rng = seed;
    const next = n => {
      rng ^= rng << 13;
      rng ^= rng >>> 17;
      rng ^= rng << 5;
      return (rng >>> 0) % n;
    };
    const terminals = new Map();
    for (let step = 0; step < 180; step++) {
      const context = `seed=${seed} step=${step}`;
      switch (next(4)) {
        case 0:
        case 1:
          run(`launch('${next(2) ? "heavy" : "ingest"}','p${step}',${1 + next(1000)},1,false)`);
          break;
        case 2: {
          const jobs = run("jobs.filter(j=>j.state==='running'||j.state==='queued').map(j=>j.id)");
          if (jobs.length) run(`cancelJob(${JSON.stringify(jobs[next(jobs.length)])})`);
          break;
        }
        default:
          advance(next(1200));
      }
      const jobs = run("jobs.filter(j=>/^p[0-9]+$/.test(j.label))");
      for (const [cls, limit] of [['heavy', 1], ['ingest', 2]]) {
        const running = jobs.filter(j => j.cls === cls && j.state === 'running');
        const waiting = jobs.filter(j => j.cls === cls && j.state === 'queued');
        assert.ok(running.length <= limit && waiting.length <= 8, context);
        for (const j of running) {
          assert.ok(j.started - j.queued < 15000, context);
          assert.ok(waiting.every(q => Number(q.label.slice(1)) > Number(j.label.slice(1))), context);
        }
      }
      for (const j of jobs) {
        if (terminals.has(j.id)) assert.equal(j.state, terminals.get(j.id), context);
        if (j.finished != null) terminals.set(j.id, j.state);
      }
    }
    advance(30000);
    assert.equal(timers.size, 0, `seed=${seed}`);
  }
});
