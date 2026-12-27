// @ts-nocheck
// Capture replay: the trimmer approved for the website preview, its code taken over as it is, in a
// shadow root (attached by /replay.js) so that its styles (trimmer.css, linked in the template) and
// the page's stay apart. Without it the still inside .rep shows.
// Same UX as the app's trim dialog: change it only when the app's changes.
import { $$ } from './dom';
import { load } from './video';

export function trimmer() {
for(const box of $$('.rep')){const R=box.shadowRoot;if(!R)continue;
const $=q=>R.querySelector(q),dlg=$('#dlg'),V=$('#v'),pic=$('#pic'),tl=$('#tl'),cv=$('#cv'),find=$('#find'),HS=$('#hs'),HE=$('#he');
const MIN=1,LOOP=20,HW=22,G=28,EDGE=56,PIC=.12,calm=matchMedia('(prefers-reduced-motion:reduce)'); // G: room at both sides where the ends stand at 0:00 and at the newest moment. EDGE: room the clip keeps from the sides when zoomed in
const BLEED=16; // the timeline element is this much wider than what is drawn, on each side, so an end at the very edge keeps 44 px
const max=600,DEF=30;let a=max-DEF,b=max,h=a,W=300,held=null,playing=false,stopAt=0,raf=0,note='';
const clamp=(v,l,u)=>Math.min(u,Math.max(l,v)),r1=v=>Math.round(v*10)/10,now=()=>performance.now();
const mm=t=>{const d=Math.round(t*10),m=Math.floor(d/600);return m+':'+String(Math.floor(d%600/10)).padStart(2,'0')+'.'+d%10},m0=t=>mm(t).slice(0,-2);
const span=d=>{d=r1(d);if(d<60)return(d%1?d.toFixed(1):d)+' s';const m=Math.floor(d/60),s=Math.round(d%60);return m+' min'+(s?' '+s+' s':'')};
const ago=t=>{const d=Math.round(max-t);return d<1?'the newest moment':span(d)+' ago'},say=t=>{$('#live').textContent=t};
// ---- picture: only the newest wish is asked of the video, and only when the last one has landed
let want=null;const pump=()=>{if(want===null||V.readyState<1||V.seeking)return;const t=want;want=null;if(Math.abs(V.currentTime-t)>.012)V.currentTime=t};
const show=t=>{want=clamp(((t%LOOP)+LOOP)%LOOP,0,LOOP-.05);pump()};for(const e of['seeked','loadeddata','loadedmetadata'])V.addEventListener(e,pump);
let primed=false;const wake=()=>{if(V&&!V.dataset.on){V.muted=true;load(V)}};for(const e of['pointerenter','focusin','keydown'])dlg.addEventListener(e,wake);
dlg.addEventListener('pointerdown',()=>{wake();if(primed)return;primed=true;if(V.readyState<2){const p=V.play();if(p)p.then(()=>{if(!playing)V.pause()}).catch(()=>{})}},{capture:true});

// ==== the view: which part of the replay the timeline shows. close = zoomed in ================
let win={from:0,w:660},goal=win,close=false,tween=0;
const wholeW=()=>max*W/(W-2*G),whole=()=>({from:-G/W*wholeW(),w:wholeW()});
const T=x=>win.from+x/W*win.w,X=t=>(t-win.from)/win.w*W;
const SHORT=()=>max/4,short=()=>b-a<SHORT();
const fit=()=>{const w=Math.max(15,(b-a)*2.2);return{from:(a+b)/2-w/2,w}};
const bound=(from,w)=>clamp(from,-G/W*w,max+G/W*w-w);
const inView=t=>t>=goal.from-1e-6&&t<=goal.from+goal.w+1e-6;
const glide=(to,snap)=>{cancelAnimationFrame(tween);goal=to;if(snap||calm.matches){win=to;return draw()}const s={...win},t0=now(),f=n=>{const k=clamp((n-t0)/260,0,1),e=1-(1-k)**3,w=s.w*Math.pow(to.w/s.w,e),q=Math.abs(to.w-s.w)<1e-6?e:(w-s.w)/(to.w-s.w);win={w,from:s.from+(to.from-s.from)*q};draw();if(k<1)tween=requestAnimationFrame(f)};tween=requestAnimationFrame(f)};
const zoomTo=(to,snap)=>{close=true;glide(to,snap)},zoomOut=snap=>{close=false;glide(whole(),snap)};
// zoom in with the moment t staying where it is on screen (as far as the sides and a short clip allow)
const around=t=>{const s=short(),w=s?fit().w:max/10,m=EDGE/W*w;let from=bound(t-clamp(X(t),EDGE,W-EDGE)/W*w,w);if(s)from=clamp(from,b+m-w,a-m);zoomTo({from,w})};
// the zoom button: the clip if it is short and you are at it, else around the playhead. Moves no time.
const zoomIn=()=>{const f=fit();if(short()&&h>=f.from&&h<=f.from+f.w)return zoomTo(f);const w=short()?f.w:max/10;zoomTo({from:bound(h-w/2,w),w})};
// after an end was let go
const afterDrag=k=>{const t=k=='a'?a:b;if(!close){if(short())around(t);else draw()}else if(short()&&((b-a)/goal.w<.3&&goal.w>15||X(a)<EDGE-.5||X(b)>W-EDGE+.5))around(t);else draw()};
// after anything else that may have left the view. set: a button or the keyboard set an end
const settle=(snap,set)=>{if(set)short()?zoomTo(fit(),snap):zoomOut(snap);else if(close&&!inView(h))zoomOut(snap);else draw()};
// the playhead moved. Never changes the zoom while a finger is down
const follow=()=>{if(close&&!held&&!inView(h))zoomOut()};

// ==== drawing =============================================================================
const stills=new Image();stills.onload=()=>draw();pic.style.backgroundImage=`url("${box.dataset.still}")`;
new IntersectionObserver((l,o)=>{if(l.some(e=>e.isIntersecting)){stills.src=box.dataset.film;o.disconnect()}},{rootMargin:'300px'}).observe(box);
let C={},em=1;const colors=()=>{const s=getComputedStyle(box);for(const k of['ground','surface','fill','hairline','text','textDim','accent','onAccent','textSecondary'])C[k]=s.getPropertyValue('--'+k).trim();em=parseFloat(s.fontSize)/16};
const rnd=n=>{const x=Math.sin(n*127.1+11.7)*43758.5453;return x-Math.floor(x)};
// made up: a steady game, some talk, and a few bursts where people laugh
const loud=s=>{let v=.16+.12*rnd(s)+.14*Math.max(0,Math.sin(s/23))*rnd(s+9);for(const[p,w,k]of[[.13,5,.5],[.31,7,.65],[.413,6,.75],[.62,4,.5],[.77,9,.7],[.93,8,1]]){const d=(s-p*max)/w;v+=k*Math.exp(-d*d)*(.55+.45*rnd(s+3))*.8}return Math.min(1,v)};
let memo=new Map;const level=(t,st)=>{const k=t+'/'+st;let v=memo.get(k);if(v===undefined){if(st<1)v=loud(Math.floor(t))*(.55+.45*rnd(t*8+3));else{v=0;for(let s=t;s<t+st;s+=Math.max(1,st/8))v=Math.max(v,loud(s))}memo.set(k,v)}return v};
// pieces of time, halved until each is narrow enough, so every piece stays on its moment
const pieces=(wide,min,fn)=>{const go=(t,st)=>{if(t>=max)return;const x0=X(t),x1=X(t+st);if(x1<0||x0>W)return;if(x1-x0>wide&&st>min){go(t,st/2);go(t+st/2,st/2)}else fn(t,st,x0,x1)};go(0,1024);go(1024,1024)};
const drawFilm=(x,y,H)=>{if(!stills.width)return;const ih=stills.height,iw=stills.width/20;pieces(Math.max(96,H*1.7),1,(t,st,x0,x1)=>{const cw=x1-x0,i=Math.floor(t%LOOP),sw=Math.min(iw,ih*cw/H),sh=Math.min(ih,sw*H/cw);x.drawImage(stills,i*iw+(iw-sw)/2,(ih-sh)/2,sw,sh,x0,y,cw+.6,H)})};
const drawWave=(x,y,H)=>pieces(9,.125,(t,st,x0,x1)=>{const v=Math.max(3,level(t,st)*H),c=(x0+x1)/2,m=t+st/2,w=Math.min(3,Math.max(1.5,(x1-x0)*.55));x.fillStyle=m>=a&&m<=b?C.text:C.textDim;x.beginPath();x.roundRect(c-w/2,y+(H-v)/2,w,v,w/2);x.fill()});
const RULE=[1,2,5,10,15,30,60,120,300,600];
const drawRule=(x,y)=>{x.font=`500 ${12*em}px Urbanist,'Segoe UI',Arial,sans-serif`;x.textAlign='center';x.textBaseline='middle';x.fillStyle=C.textSecondary;const gap=46*em,put=[],st=RULE.find(s=>s/win.w*W>=gap)||600;for(let t=Math.max(0,Math.ceil(win.from/st)*st);t<=max&&t<=win.from+win.w;t+=st){const p=X(t),w=x.measureText(m0(t)).width/2,c=clamp(p,w,W-w);if(put.some(q=>Math.abs(q-c)<gap*.86))continue;put.push(c);x.fillRect(p-.5,y,1,4);x.fillText(m0(t),c,y+11*em+1)}};
const drawEnd=(x,px,k,y,H,on)=>{const s=k=='a',l=s?px-HW:px;x.fillStyle=C.accent;x.beginPath();x.roundRect(l,y,HW,H,s?[10,0,0,10]:[0,10,10,0]);x.fill();if(on){x.fillStyle='#fff';x.globalAlpha=.18;x.fill();x.globalAlpha=1}
 x.strokeStyle=C.onAccent;x.lineWidth=2.6;x.lineCap=x.lineJoin='round';const cx=l+HW/2,cy=y+H/2,d=s?-1:1;x.beginPath();x.moveTo(cx-d*2.5,cy-5);x.lineTo(cx+d*2.5,cy);x.lineTo(cx-d*2.5,cy+5);x.stroke();
 if(R.activeElement==(s?HS:HE)&&(s?HS:HE).matches(':focus-visible')){x.strokeStyle=C.onAccent;x.lineWidth=2;x.beginPath();x.roundRect(l+3,y+3,HW-6,H-6,5);x.stroke()}};
const headLine=(x,px,y,H)=>{if(px<-2||px>W+2)return;x.fillStyle=C.surface;x.beginPath();x.roundRect(px-2.5,y,5,H,2);x.fill();x.beginPath();x.arc(px,y,9.5,0,7);x.fill();x.fillStyle=C.text;x.beginPath();x.roundRect(px-1.5,y,3,H,1.5);x.fill();x.beginPath();x.arc(px,y,7.5,0,7);x.fill()};
const place=(e,px)=>{e.style.left=clamp(px,-60,W+16)+BLEED+'px'};
const pc=t=>clamp(t/max,0,1)*100+'%';
function draw(){
 const r=tl.getBoundingClientRect(),d=Math.min(3,devicePixelRatio||1);W=r.width-2*BLEED;const cw=Math.round(r.width*d),ch=Math.round(r.height*d);if(cv.width!=cw||cv.height!=ch){cv.width=cw;cv.height=ch}
 const x=cv.getContext('2d');x.setTransform(d,0,0,d,BLEED*d,0);x.clearRect(-BLEED,0,r.width,r.height);
 const y=10,F=44,H=64,xa=X(a),xb=X(b);
 x.save();x.beginPath();x.roundRect(0,y,W,H,10);x.clip();x.fillStyle=C.fill;x.fillRect(0,y,W,H);
 const x0=X(0),x1=X(max);x.save();x.beginPath();x.rect(x0,y,x1-x0,H);x.clip();x.fillStyle=C.surface;x.fillRect(0,y,W,H);x.fillStyle=C.fill;x.globalAlpha=.7;x.fillRect(0,y,W,H);x.globalAlpha=1;drawFilm(x,y,F);drawWave(x,y+F+2,H-F-5);
 x.fillStyle=C.ground;x.globalAlpha=xb<0||xa>W?.3:.58;x.fillRect(0,y,xa,F);x.fillRect(xb,y,W-xb,F);x.globalAlpha=1;x.restore();
 x.fillStyle=C.accent;x.fillRect(xa,y,xb-xa,3);x.fillRect(xa,y+H-3,xb-xa,3);x.globalAlpha=.22;x.fillRect(xa,y+F,xb-xa,H-F);x.globalAlpha=1;
 drawEnd(x,xa,'a',y,H,held&&held.k=='a');drawEnd(x,xb,'b',y,H,held&&held.k=='b');x.restore();
 headLine(x,X(h),y,H);drawRule(x,y+H+2);
 place(HS,xa-44);place(HE,xb);HS.style.visibility=xa>4&&xa<W+HW+6?'':'hidden';HE.style.visibility=xb<W-4&&xb>-HW-6?'':'hidden';
 // which part is in view
 dlg.classList.toggle('zoomed',close);const zt=close?'Zoom out':'Zoom in';if($('#zt').textContent!=zt)$('#zt').textContent=zt;
 const l=pc(win.from),vw=$('#mv');vw.style.left=`min(${l}, 100% - 20px)`;vw.style.width=(clamp((win.from+win.w)/max,0,1)-clamp(win.from/max,0,1))*100+'%';$('#mc').style.left=pc(a);$('#mc').style.width=(b-a)/max*100+'%';$('#mh').style.left=pc(h);
 // words
 $('#now').textContent=mm(h);$('#dur').textContent=span(b-a);$('#size').textContent='about '+Math.max(1,Math.round((b-a)*.75))+' MB';$('#t0').textContent=mm(a);$('#t1').textContent=mm(b);
 $('#go span').textContent=dlg.classList.contains('done')?'Done':'Capture '+span(b-a);
 const k=held&&(held.k=='a'||held.k=='b')&&held.k;$('#bigt').textContent=mm(k=='b'?b:h);$('#bigs').textContent=k?(k=='a'?'Start':'End')+' · clip is '+span(b-a):ago(h);
 find.setAttribute('aria-valuemax',max);find.setAttribute('aria-valuenow',r1(h));find.setAttribute('aria-valuetext',mm(h)+', '+ago(h)+(h>=a&&h<=b?', in your clip':''));
 for(const[e,v,l,u]of[[HS,a,0,b-MIN],[HE,b,a+MIN,max]]){e.setAttribute('aria-valuemin',r1(l));e.setAttribute('aria-valuemax',r1(u));e.setAttribute('aria-valuenow',r1(v));e.setAttribute('aria-valuetext',mm(v)+', clip is '+span(b-a))}
 for(const i of R.querySelectorAll('[name=q]'))i.checked=Math.abs(b-max)<.05&&Math.abs(b-a-i.value)<.05}
let bigT=0;const flash=ms=>{pic.classList.add('scrub');clearTimeout(bigT);if(ms)bigT=setTimeout(()=>pic.classList.remove('scrub'),ms)};
const tell=t=>{note=t;$('#note').textContent=t;pic.classList.toggle('noted',!!t)};
const blink=l=>{for(const k of['a','b']){const e=$(k=='a'?'#sh':'#eh');e.classList.remove('pop');if(l.includes(k)){void e.offsetWidth;e.classList.add('pop')}}};

// ==== what a person can do ================================================================
const head=t=>{h=clamp(t,0,max);show(h>=max?max-.04:h)};
const setEnd=(k,t)=>{t=r1(t);tell('');if(k=='a'){a=clamp(t,0,b-MIN);head(a)}else{b=clamp(t,a+MIN,max);h=b;show(b-.04)}};
// "Start here" moves the start and nothing else, "End here" the end and nothing else.
// Only when that is impossible, because the other end would be on the wrong side, the other end opens up to the replay's own end, and the picture says so.
const here=k=>{stop();const t=r1(h);let far=false;
 if(k=='a'){a=Math.min(t,max-MIN);if(t>=b&&b<max){b=max;far=true}else b=Math.max(b,r1(a+MIN))}
 else if(t<a){b=Math.max(t,MIN);a=0;far=true}else b=Math.min(max,Math.max(t,r1(a+MIN)));
 a=r1(a);b=r1(b);tell(far?(k=='a'?'The old end came before this, so the clip runs to the end.':'The old start came after this, so the clip starts at 0:00.'):'');blink(far?'ab':k);settle(false,true);
 draw();say((k=='a'?'Clip starts at '+mm(a):'Clip ends at '+mm(b))+'. It is '+span(b-a)+' long. '+note)};
const last=L=>{stop();tell('');b=max;a=max-Math.min(max,L);head(a);blink('ab');close&&short()?zoomTo(fit()):zoomOut();draw();say('The last '+span(b-a))};
let pv=0,lt=0;
const stop=()=>{if(!playing)return;playing=false;cancelAnimationFrame(raf);V.pause();dlg.classList.remove('playing');$('#play').setAttribute('aria-label','Play')};
const tick=n=>{if(!playing)return;let d=(n-lt)/1000;lt=n;if(V.readyState>2&&!V.seeking){d=(V.currentTime-pv+LOOP)%LOOP;if(d>LOOP/2)d=0;pv=V.currentTime}else if(V.readyState)d=0;
 h=Math.min(stopAt,h+d);if(h>=stopAt-.02){h=stopAt;stop();settle();return}follow();draw();raf=requestAnimationFrame(tick)};
const play=()=>{if(playing)return stop(),settle();wake();tell('');if(Math.abs(h-b)<.1||h>=max-.05)head(a);const inside=h>=a-.05&&h<b;stopAt=inside?b:max;settle();pic.classList.remove('scrub');want=null;if(V.readyState){V.currentTime=h%LOOP;pv=V.currentTime}else V.addEventListener('loadedmetadata',()=>{if(playing){V.currentTime=h%LOOP;pv=V.currentTime}},{once:true});playing=true;dlg.classList.add('playing');$('#play').setAttribute('aria-label','Pause');V.play().catch(()=>{});lt=now();raf=requestAnimationFrame(tick)};

// ==== pointers ============================================================================
const left=()=>tl.getBoundingClientRect().left+BLEED;
function drag(el,k,{down,move,up,tap}){el.addEventListener('pointerdown',e=>{if(e.button||held)return;e.stopPropagation();const s={k,el,x0:e.clientX,x:e.clientX,id:e.pointerId,moved:false,touch:e.pointerType!='mouse',h,off:0};held=s;el.setPointerCapture(e.pointerId);stop();cancelAnimationFrame(tween);goal=win;down&&down(s,e);if(el!=pic)loop()});
 el.addEventListener('pointermove',e=>{const s=held;if(!s||s.id!=e.pointerId||s.el!=el)return;if(!s.moved&&Math.abs(e.clientX-s.x0)<(s.touch?6:3))return;let first=!s.moved;if(first){s.moved=true;el.classList.add('held');s.slop=clamp(e.clientX-s.x0,s.touch?-6:-3,s.touch?6:3);s.off+=s.slop}s.x=e.clientX;move(s,e)});
 const done=e=>{const s=held;if(!s||s.id!=e.pointerId||s.el!=el)return;held=null;el.classList.remove('held');if(e.type=='pointercancel'&&!s.moved&&s.touch){head(s.h);settle(true);pic.classList.remove('scrub');return}if(!s.moved&&tap)tap(s);else up(s,e);flash(700);draw()};el.addEventListener('pointerup',done);el.addEventListener('pointercancel',done);
 // a sideways drag is ours: without this the browser counts a flick as a fling and swallows the next tap
 el.addEventListener('touchmove',e=>{if(held&&held.el==el&&held.moved)e.preventDefault()},{passive:false})}
// the picture: side to side, the same pace everywhere
drag(pic,'pic',{down:()=>{},move:(s,e)=>{if(!s.used){s.used=1;s.h1=h;dlg.classList.add('used');tell('')}head(s.h1+(e.clientX-s.x0-s.slop)*PIC);flash();draw()},up:()=>settle(),tap:()=>{play();clearTimeout(bigT);setTimeout(()=>pic.classList.remove('scrub'))}});
// zoomed in, an end held at a side of the timeline scrolls on; the zoom does not change
let loopOn=false;const loop=()=>{if(loopOn)return;loopOn=true;let l=now();const f=n=>{const s=held;if(!s||s.el==pic)return loopOn=false;const d=Math.min(.05,Math.max(0,n-l)/1000);l=n;
  if((s.k=='a'||s.k=='b')&&s.moved&&close){const x=s.x-left(),dir=x<14?-1:x>W-14?1:0,v=s.k=='a'?a:b;
   if(dir&&(s.x-s.x0)*dir>0&&(dir<0?v>(s.k=='a'?0:a+MIN):v<(s.k=='a'?b-MIN:max))){s.push=(s.push||0)+d;
    const over=dir<0?14-x:x-(W-14),speed=win.w*(.35+Math.min(1,over/24)*.5)*Math.exp(Math.min(2.2,s.push)),m=G/W*win.w;
    win={w:win.w,from:clamp(win.from+dir*speed*d,Math.min(win.from,-m),Math.max(win.from,max+m-win.w))};goal=win;setEnd(s.k,T(x-s.off));draw()}else s.push=0}
  requestAnimationFrame(f)};requestAnimationFrame(f)};
// the timeline between and beside the ends: only the playhead
const px=e=>e.clientX-left();
drag(find,'head',{down:(s,e)=>{tell('');const o=px(e)-X(h);s.off=Math.abs(o)<=14?o:0;head(T(clamp(px(e)-s.off,G/4,W-G/4)));flash();draw()},
 move:(s,e)=>{tell('');if(s.slop){s.off-=s.slop;s.slop=0}head(T(clamp(px(e)-s.off,0,W)));flash();draw()},up:()=>draw(),tap:()=>settle()});
// the ends
for(const[el,k]of[[HS,'a'],[HE,'b']])drag(el,k,{down:(s,e)=>{const v=k=='a'?a:b;s.off=px(e)-X(v);el.focus({preventScroll:true});head(v);if(k=='b')show(b-.04);flash();draw()},
 move:(s,e)=>{setEnd(k,clamp(T(px(e)-s.off),0,max));flash();draw()},
 up:()=>{blink(k);afterDrag(k)},
 tap:()=>{close?settle():around(k=='a'?a:b)}});
// the bar above the timeline: slides the part in view, and never the clip. The playhead keeps its place on screen, so the picture shows what is slid over
const map=$('#map'),spot=e=>{const r=map.getBoundingClientRect(),m=r.width,p=e.clientX-r.left,l=Math.min(clamp(win.from/max,0,1)*m,m-20),u=Math.max(l+20,clamp((win.from+win.w)/max,0,1)*m);return{p,m,on:p>=l-10&&p<=u+10}};
const lookAt=t=>{const w=goal.w;head(t);zoomTo({w,from:bound(t-w/2,w)})};
drag(map,'map',{down:(s,e)=>{const q=spot(e);s.p=q.p;s.m=q.m;s.on=q.on;s.off=q.on?q.p-(win.from+win.w/2)/max*q.m:0;s.at=inView(h)?(h-win.from)/win.w:.5},
 move:(s,e)=>{tell('');const w=win.w,from=bound((spot(e).p-s.off)/s.m*max-w/2,w);win=goal={w,from};head(from+s.at*w);flash();draw()},up:()=>{},
 tap:s=>{const t=s.p/s.m*max,pad=8/s.m*max;tell('');if(t>=a-pad&&t<=b+pad){if(!short())return lookAt(clamp(t,a,b));const f=fit();if(h<f.from||h>f.from+f.w)head(a);zoomTo(f)}else if(!s.on)lookAt(clamp(t,0,max))}});
map.addEventListener('pointermove',e=>{if(!held)map.classList.toggle('grab',spot(e).on)});
for(const e of[tl,map])e.addEventListener('contextmenu',e=>e.preventDefault());
// ---- wheel: over the timeline a notch is a step; on the picture only sideways, so the dialog still scrolls
let lastScroll=0;addEventListener('scroll',()=>{lastScroll=now()},{passive:true});
const wheel=el=>e=>{if(e.ctrlKey||held)return;const side=Math.abs(e.deltaX)>Math.abs(e.deltaY)||e.shiftKey;if(!side&&(el==pic||now()-lastScroll<300))return;e.preventDefault();stop();const d=(Math.abs(e.deltaX)>Math.abs(e.deltaY)?e.deltaX:e.deltaY)*(e.deltaMode==1?33:1);if(!d)return;tell('');
 head(h+d*(el==pic?PIC:win.w/W/4));follow();flash(700);draw()};
for(const el of[tl,pic])el.addEventListener('wheel',wheel(el),{passive:false});
// ---- keys: arrows 1 s, Shift or Page 10 s, comma and period 0.1 s, on whichever slider has the focus; the playhead when none has
const step=e=>{const k=e.key,f=k=='ArrowRight'||k=='ArrowUp'||k=='.'||k=='>'||k=='PageUp'?1:k=='ArrowLeft'||k=='ArrowDown'||k==','||k=='<'||k=='PageDown'?-1:0;return f*('.,<>'.includes(k)?.1:k.startsWith('Page')||e.shiftKey?10:1)};
// zoomed in, an end moved by key stays in view: a short clip is refitted, a long one scrolls
const keep=t=>{if(!close)return draw();if(short())return zoomTo(fit(),1);const x=X(t);if(x<EDGE||x>W-EDGE)zoomTo({w:win.w,from:bound(t-(x<EDGE?EDGE:W-EDGE)/W*win.w,win.w)},1);else draw()};
dlg.addEventListener('keydown',e=>{const t=e.target,sl=t.getAttribute('role')=='slider';if(e.ctrlKey||e.metaKey||e.altKey||t.id=='name')return;const k=e.key.toLowerCase();
 if(k=='i'||k=='o'){e.preventDefault();return here(k=='i'?'a':'b')}if(k==' '&&(sl||t==dlg)){e.preventDefault();return play()}
 if(!sl)return;let d=step(e),to=null;const cur=t==HS?a:t==HE?b:h;if(k=='home')to=0;else if(k=='end')to=max;else if(d)to=cur+d;if(to===null)return;e.preventDefault();stop();tell('');if(t==find)head(to),settle(1);else{setEnd(t==HS?'a':'b',to);keep(t==HS?a:b)}flash(900);draw()});
for(const e of[HS,HE]){e.addEventListener('focus',()=>{if(!held&&!playing&&e.matches(':focus-visible'))short()?zoomTo(fit()):draw()});e.addEventListener('blur',()=>draw())}
const clicked=e=>{if(e.detail)find.focus({preventScroll:true})};
$('#sh').onclick=e=>{clicked(e);here('a')};$('#eh').onclick=e=>{clicked(e);here('b')};$('#play').onclick=e=>{clicked(e);play()};
$('#quick').addEventListener('click',e=>{if(e.target.name=='q'){clicked(e);last(+e.target.value)}});
$('#zoom').onclick=e=>{clicked(e);close?zoomOut():zoomIn();say('The timeline shows '+m0(Math.max(0,goal.from))+' to '+m0(Math.min(max,goal.from+goal.w)))};
// ---- the dialog around it, and the switches outside it
const dest=()=>$('[name=d]:checked').value,picks={ch:$('#pc'),dm:$('#pm')};
const fail=t=>{$('#err').textContent=t;$('#errw').hidden=!t};
const picked=()=>{for(const k in picks)picks[k].hidden=dest()!=k;fail('')};
for(const i of R.querySelectorAll('[name=d]'))i.addEventListener('change',picked);
for(const k in picks)picks[k].addEventListener('change',()=>fail(''));
let toastT=0;const toast=t=>{$('#toast').textContent=t;clearTimeout(toastT);if(t)toastT=setTimeout(()=>toast(''),4000)};
$('#go').onclick=()=>{if(dlg.classList.contains('done')){dlg.classList.remove('done');return open()}stop();const d=dest();toast('');
 if(picks[d]&&!picks[d].querySelector('select').value)return fail(d=='ch'?'Please select a channel':'Please select a DM conversation');fail('');
 if(d=='dl'){open();return toast('Replay clip downloaded successfully!')}
 $('#sv2').textContent=$('#name').value.trim()||$('#name').placeholder;$('#pub').checked=false;dlg.classList.add('done');draw()};
$('#cancel').onclick=()=>open();
const open=()=>{dlg.classList.remove('done');$('[value=lib]').checked=true;picked();$('#name').value='';for(const k in picks)picks[k].querySelector('select').value='';stop();cancelAnimationFrame(tween);tell('');a=max-DEF;b=max;head(a);W=tl.getBoundingClientRect().width-2*BLEED;close=false;win=goal=whole();draw()};
document.addEventListener('visibilitychange',()=>{if(document.hidden)stop()});
let wasW=0;new ResizeObserver(()=>{W=tl.getBoundingClientRect().width-2*BLEED;if(W!=wasW&&!held){wasW=W;if(!close)win=goal=whole()}draw()}).observe(tl);
new IntersectionObserver(l=>{if(!l[l.length-1].isIntersecting)stop()}).observe(box);
// the page's colors can change under the canvas
const repaint=()=>requestAnimationFrame(()=>{colors();draw()});for(const e of['change','input','click'])box.closest('.site').addEventListener(e,repaint);matchMedia('(prefers-color-scheme: light)').addEventListener('change',repaint);document.fonts.ready.then(()=>draw());
colors();open();window.__trim=()=>({a,b,h,max,W,win:{...win},close,playing,note,seeking:V.seeking,held:held&&held.k});}
}
