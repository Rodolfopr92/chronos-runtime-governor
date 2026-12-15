// Phase 3 simulation only; no real time, processes, or resources.
const N=12, SLOTS=8, MIB=512, QCAP=32, END=12_000, LIMIT=200, STEP_MS=10;
const MASK=(1n<<64n)-1n, SEED=0x4348524f4e4f53n;
const scenarios=["equal","equal-slow","mixed","burst-heavy-origin","idle-burst-cancel","mixed-overrun"];
function check(x, info) { if(!x) throw Error(info); }
function makeTrace(s) {
  let state=SEED;
  function draw() {
    state^=(state<<13n)&MASK; state^=state>>7n; state^=(state<<17n)&MASK;
    return Number(state>>32n);
  }
  const result=[];
  for(let who=0;who<N;who++) for(let t=draw()%14;t<END;) {
    const a=draw(), b=draw(), phase=s==="idle-burst-cancel";
    const [mem,dur]=s.startsWith("equal")?[192,29+a%13]:
      who%3===0?[192,58+a%35]:who%3===1?[96,16+a%23]:[32,3+a%12];
    if(!phase||t%600<200) result.push({t,who,mem,work:dur*(s==="mixed-overrun"&&mem<192&&b%13===0?12:1),
      slow:(s==="equal-slow"||phase)&&who%4===0?39:0,
      cancel:(phase||s==="mixed-overrun")&&b%5===0?t+10+b%45:Infinity});
    t+=s==="burst-heavy-origin"&&who===0?1+a%3:phase?(t%600<200?5+a%12:600-t%600+a%7):11+a%38;
  }
  for(const r of result) r.tie=draw();
  return result.sort((a,b)=>a.t-b.t||a.tie-b.tie||a.who-b.who);
}
const row=()=>({offered:0,completed:0,within:0,busy:0,full:0,timeout:0,cancel:0,max_queued:0,waits:[],exec:[]});
function pct(input,p) {
  return input.length ? [...input].sort((a,b)=>a-b)[Math.ceil(p*input.length/100)-1]*STEP_MS : null;
}
function jain(xs){
  const squareSum=xs.reduce((s,x)=>s+x*x,0);
  return squareSum?(xs.reduce((s,x)=>s+x,0)**2)/(xs.length*squareSum):null;
}
function pack({waits,exec,...x}){
  return {...x,admitted:waits.length,queue_age_max_ms:x.max_queued*STEP_MS,
    wait_ms:[50,95,99,100].map(p=>pct(waits,p)),execution_ms:[50,95,99,100].map(p=>pct(exec,p))};
}
function sim(trace, scenario, alt) {
  const stats=Array.from({length:N},row), held=new Uint32Array(N);
  let q=[], running=[], peak=0, next=0, mem=0, bypasses=0, hol=0, memTime=0, slotTime=0;
  for(let t=0;t<END||q.length||running.length;t++) {
    running=running.filter(r=>{
      if(r.finish>t)return true;
      const x=stats[r.who];
      x.completed++; x.within+=Number(t<END); x.exec.push(r.work);
      held[r.who]=t+r.slow;mem-=r.mem;return false;
    });
    q=q.filter(r=>{
      const x=stats[r.who];
      if(r.cancel<=t)x.cancel++;else if(t-r.t>=LIMIT)x.timeout++;else return true;
      x.max_queued=Math.max(x.max_queued,t-r.t);
      return false;
    });
    let blocked=false;
    for(;;) {
      while(q.length&&running.length<SLOTS) {
        const h=q[0];let pos=0;
        if(mem+h.mem>MIB) {
          pos=q.findIndex(w=>mem+w.mem<=MIB);
          if(pos<0)break;
          blocked=true;
          if(!alt||h.bypasses>=2||t-h.t>=20)break;
          h.bypasses++;bypasses++;
        }
        const [r]=q.splice(pos,1);
        const x=stats[r.who];x.waits.push(t-r.t);x.max_queued=Math.max(x.max_queued,t-r.t);
        running.push({...r,finish:t+r.work});mem+=r.mem;
      }
      if(next>=trace.length||trace[next].t!==t)break;
      const r=trace[next++], x=stats[r.who];x.offered++;
      if(held[r.who]>t||q.some(w=>w.who===r.who)||running.some(w=>w.who===r.who))x.busy++;
      else if(q.length>=QCAP)x.full++;
      else {q.push({...r,bypasses:0});
        if(q.length>1||running.length===SLOTS||mem+r.mem>MIB)peak=Math.max(peak,q.length);
      }
    }
    check(mem>=0&&mem<=MIB&&running.length<=SLOTS&&q.length<=QCAP,"budget");
    check(mem===running.reduce((s,r)=>s+r.mem,0),"reservation accounting");
    check(new Set([...running,...q].map(r=>r.who)).size===running.length+q.length,"app lease");
    if(t<END){hol+=Number(blocked);memTime+=mem;slotTime+=running.length;}
  }
  check(mem===0&&next===trace.length&&peak>0,"drain and saturation");
  check(!scenario.startsWith("equal")||bypasses===0,"homogeneous non-reordering");
  const total=row();
  for(const x of stats) {
    check(x.offered===x.completed+x.busy+x.full+x.timeout+x.cancel,"terminal accounting");
    check(x.waits.length===x.completed,"duplicate or unfinished job");
    for(const k of ["offered","completed","within","busy","full","timeout","cancel"])total[k]+=x[k];
    total.waits.push(...x.waits); total.exec.push(...x.exec); total.max_queued=Math.max(total.max_queued,x.max_queued);
  }
  return {scenario,policy:alt?"bounded-skip":"fifo",...pack(total),
    peak_queue:peak,hol_ticks_10ms:hol,bypasses,reserved_mib_util:memTime/(END*MIB),slot_util:slotTime/(END*SLOTS),
    jain_completed:jain(stats.map(x=>x.within)),jain_demand_normalized:jain(stats.map(x=>x.within/x.offered)),
    jobs_per_sim_second:total.within/(END/100),per_application:stats.map((x,id)=>({id,...pack(x)}))};
}
const scenarios_report=scenarios.flatMap(s=>{
  const trace=makeTrace(s);return [sim(trace,s,false),sim(trace,s,true)];
});
const result={model:"chronos-workspace-admission-simulation",source_baseline:"2582be950ed62a62da9264cb58723842b0152beb",seed_hex:SEED.toString(16),
  tick_ms:STEP_MS,horizon_ticks:END,percentiles:[50,95,99,100],rows:scenarios_report};
console.log(JSON.stringify(result,null,2));
