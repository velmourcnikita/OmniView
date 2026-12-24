"use strict";
const $=s=>document.querySelector(s);
const SVG='http://www.w3.org/2000/svg';
const DEFAULT_API='http://127.0.0.1:8787';
// Official Google Material Symbols (outlined 24px), viewBox="0 -960 960 960".
const ICONS={
 bolt:'m422-232 207-248H469l29-227-185 267h139l-30 208ZM320-80l40-280H160l360-520h80l-40 320h240L400-80h-80Zm151-390Z',
 cleaning_services:'M120-40v-280q0-83 58.5-141.5T320-520h40v-320q0-33 23.5-56.5T440-920h80q33 0 56.5 23.5T600-840v320h40q83 0 141.5 58.5T840-320v280H120Zm80-80h80v-120q0-17 11.5-28.5T320-280q17 0 28.5 11.5T360-240v120h80v-120q0-17 11.5-28.5T480-280q17 0 28.5 11.5T520-240v120h80v-120q0-17 11.5-28.5T640-280q17 0 28.5 11.5T680-240v120h80v-200q0-50-35-85t-85-35H320q-50 0-85 35t-35 85v200Zm320-400v-320h-80v320h80Zm0 0h-80 80Z',
 memory:'M360-360v-240h240v240H360Zm80-80h80v-80h-80v80Zm-80 320v-80h-80q-33 0-56.5-23.5T200-280v-80h-80v-80h80v-80h-80v-80h80v-80q0-33 23.5-56.5T280-760h80v-80h80v80h80v-80h80v80h80q33 0 56.5 23.5T760-680v80h80v80h-80v80h80v80h-80v80q0 33-23.5 56.5T680-200h-80v80h-80v-80h-80v80h-80Zm320-160v-400H280v400h400ZM480-480Z',
 monitor:'M240-120v-80l40-40H160q-33 0-56.5-23.5T80-320v-440q0-33 23.5-56.5T160-840h640q33 0 56.5 23.5T880-760v440q0 33-23.5 56.5T800-240H680l40 40v80H240Zm-80-200h640v-440H160v440Zm0 0v-440 440Z',
 computer:'M40-120v-80h880v80H40Zm120-120q-33 0-56.5-23.5T80-320v-440q0-33 23.5-56.5T160-840h640q33 0 56.5 23.5T880-760v440q0 33-23.5 56.5T800-240H160Zm0-80h640v-440H160v440Zm0 0v-440 440Z',
 check:'M382-240 154-468l57-57 171 171 367-367 57 57-424 424Z',
 history:'M480-120q-138 0-240.5-91.5T122-440h82q14 104 92.5 172T480-200q117 0 198.5-81.5T760-480q0-117-81.5-198.5T480-760q-69 0-129 32t-101 88h110v80H120v-240h80v94q51-64 124.5-99T480-840q75 0 140.5 28.5t114 77q48.5 48.5 77 114T840-480q0 75-28.5 140.5t-77 114q-48.5 48.5-114 77T480-120Zm112-192L440-464v-216h80v184l128 128-56 56Z',
 warning:'m40-120 440-760 440 760H40Zm138-80h604L480-720 178-200Zm302-40q17 0 28.5-11.5T520-280q0-17-11.5-28.5T480-320q-17 0-28.5 11.5T440-280q0 17 11.5 28.5T480-240Zm-40-120h80v-200h-80v200Zm40-100Z',
 error:'M480-280q17 0 28.5-11.5T520-320q0-17-11.5-28.5T480-360q-17 0-28.5 11.5T440-320q0 17 11.5 28.5T480-280Zm-40-160h80v-240h-80v240Zm40 360q-83 0-156-31.5T197-197q-54-54-85.5-127T80-480q0-83 31.5-156T197-763q54-54 127-85.5T480-880q83 0 156 31.5T763-763q54 54 85.5 127T880-480q0 83-31.5 156T763-197q-54 54-127 85.5T480-80Zm0-80q134 0 227-93t93-227q0-134-93-227t-227-93q-134 0-227 93t-93 227q0 134 93 227t227 93Zm0-320Z'
};
const EVENT_ICON={clean_temp:'cleaning_services',optimize_memory:'memory',quality_profile:'monitor',command:'bolt',status_change:'warning',node_online:'check'};
const CARD_ACTIONS=[['CleanTemp','Temp','cleaning_services'],['OptimizeMemory','RAM','memory'],['SetQualityProfile','640px','monitor']];
const cardCache=new Map();
let apiOrigin=DEFAULT_API,online=false,busy=false,autoTimer,toastTimer;
let nodes=[],room='',statusFilter='all',query='',roomSignature='',eventSignature='';

function icon(name,cls='ms'){
 const svg=document.createElementNS(SVG,'svg');
 svg.setAttribute('class',cls);svg.setAttribute('viewBox','0 -960 960 960');svg.setAttribute('fill','currentColor');svg.setAttribute('aria-hidden','true');
 const path=document.createElementNS(SVG,'path');path.setAttribute('d',ICONS[name]||ICONS.history);
 svg.append(path);return svg;
}
function toast(text){const el=$('#toast');el.textContent=text;el.hidden=false;clearTimeout(toastTimer);toastTimer=setTimeout(()=>el.hidden=true,5000);}
function clock(sec){return new Date(sec*1000).toLocaleTimeString('ru',{hour:'2-digit',minute:'2-digit',second:'2-digit'});}
function shortArch(a){return a==='x86_64'||a==='amd64'?'x64':a==='x86'||a==='i686'?'x86':a||'—';}
function uptime(sec){
 const d=Math.floor((sec||0)/86400),h=Math.floor(((sec||0)%86400)/3600),m=Math.floor(((sec||0)%3600)/60);
 return d>0?`${d}д ${h}ч`:h>0?`${h}ч ${m}м`:`${m}м`;
}
function cpuLabel(load,mhz){
 const pct=`${Math.round(load||0)}%`;
 return mhz?`${pct} · ${(mhz/1000).toLocaleString('ru',{minimumFractionDigits:1,maximumFractionDigits:1})} ГГц`:pct;
}
function applyTheme(theme){
 document.documentElement.dataset.theme=theme;
 $('#lightIcon').toggleAttribute('hidden',theme==='light');$('#darkIcon').toggleAttribute('hidden',theme!=='light');
 try{localStorage.setItem('healthcore-theme',theme);}catch{}
}
function initTheme(){let saved='dark';try{saved=localStorage.getItem('healthcore-theme')||'dark';}catch{}applyTheme(saved==='light'?'light':'dark');}
function candidateOrigins(){
 const list=[];
 const override=new URLSearchParams(location.search).get('api');
 if(override&&/^https?:\/\/[^/\s]+$/i.test(override))list.push(override.replace(/\/+$/,''));
 if(location.protocol==='http:'||location.protocol==='https:'){
  if(location.origin!==DEFAULT_API)list.push(DEFAULT_API);
  list.push(location.origin);
 }else list.push(DEFAULT_API);
 return [...new Set(list)];
}
async function detectApi(){
 for(const origin of candidateOrigins()){
  try{
   const res=await fetch(origin+'/api/health',{cache:'no-store'});
   if(!res.ok)continue;
   const data=await res.json().catch(()=>({}));
   if(data.ok===true){apiOrigin=origin;return true;}
  }catch{}
 }
 return false;
}
async function api(path,options={}){
 const res=await fetch(apiOrigin+path,{cache:'no-store',...options});
 const data=await res.json().catch(()=>({}));
 if(!res.ok||data.ok===false)throw new Error(data.error||`Ошибка сервера (${res.status})`);
 return data;
}
function setLink(state,text){online=state;$('#link').dataset.online=state?'true':'false';$('#linkText').textContent=text;$('#offline').hidden=state;}
async function refresh(){
 if(busy)return;busy=true;
 try{
  if(!online&&!await detectApi())throw new Error('offline');
  const [health,nodeData,eventData]=await Promise.all([api('/api/health'),api('/api/nodes'),api('/api/events')]);
  nodes=nodeData.nodes||[];
  const temp=health.freed_temp_mb||0,ram=health.freed_ram_mb||0;
  $('#sumTotal').textContent=health.nodes_total??nodes.length;
  $('#sumOnline').textContent=health.nodes_online??0;
  $('#sumHealth').textContent=`${health.average_health??0}%`;
  $('#sumFreed').textContent=`${(temp+ram).toLocaleString('ru')} МБ`;
  $('#freedBox').title=`Temp: ${temp.toLocaleString('ru')} МБ · RAM: ${ram.toLocaleString('ru')} МБ`;
  $('#demoTag').hidden=!health.simulated;
  setLink(true,`Онлайн · ${new Date().toLocaleTimeString('ru',{hour:'2-digit',minute:'2-digit'})}`);
  renderRooms();renderNodes();renderEvents(eventData.events||[]);
 }catch{setLink(false,'Нет связи');}
 finally{busy=false;}
}
function renderRooms(){
 const values=[...new Set(nodes.map(n=>n.room).filter(Boolean))].sort((a,b)=>a.localeCompare(b,'ru',{numeric:true}));
 const sig=values.join('\u0000');if(sig===roomSignature)return;
 roomSignature=sig;if(room&&!values.includes(room))room='';
 const box=$('#rooms');box.replaceChildren();
 for(const value of ['',...values]){
  const b=document.createElement('button');b.type='button';b.dataset.room=value;
  b.textContent=value||'Все';if(value)b.title=`Кабинет ${value}`;
  b.addEventListener('click',()=>{room=value;updateRooms();updatePrepare();renderNodes();});
  box.append(b);
 }
 updateRooms();
}
function updateRooms(){for(const b of $('#rooms').children){const sel=b.dataset.room===room;b.classList.toggle('selected',sel);b.setAttribute('aria-pressed',sel?'true':'false');}}
function updatePrepare(){$('#prepare').disabled=!room;$('#prepare').title=room?`Кабинет ${room}: CleanTemp + OptimizeMemory`:'Выбери кабинет';}
function metricRow(label){
 const row=document.createElement('div');row.className='tel-row';
 const name=document.createElement('span');name.textContent=label;
 const track=document.createElement('div');track.className='track';
 const bar=document.createElement('div');bar.className='bar';track.append(bar);
 const val=document.createElement('span');
 row.append(name,track,val);
 return {row,bar,val};
}
function setMetric(part,pct,text,tone){part.val.textContent=text;part.bar.style.width=`${Math.max(0,Math.min(100,pct))}%`;part.bar.dataset.tone=tone;}
function createCard(node){
 const card=document.createElement('article');card.className='node';
 const top=document.createElement('div');top.className='node-top';
 const title=document.createElement('div');
 const host=document.createElement('strong');host.className='host';
 const meta=document.createElement('span');meta.className='meta';
 title.append(host,meta);
 const score=document.createElement('span');score.className='score';
 top.append(title,score);
 const telemetry=document.createElement('div');telemetry.className='telemetry';
 const cpu=metricRow('CPU'),ram=metricRow('RAM'),disk=metricRow('Disk');
 telemetry.append(cpu.row,ram.row,disk.row);
 const actions=document.createElement('div');actions.className='node-actions';
 const buttons={};
 for(const [key,label,glyph] of CARD_ACTIONS){
  const b=document.createElement('button');b.type='button';b.dataset.cmd=key;b.dataset.label=label;b.title=label;
  b.append(icon(glyph),document.createTextNode(label));
  b.addEventListener('click',()=>sendCommand(node,key,b));
  actions.append(b);buttons[key]=b;
 }
 card.append(top,telemetry,actions);
 $('#nodes').append(card);
 return {card,host,meta,score,cpu,ram,disk,buttons};
}
function visibleNodes(){
 const q=query.trim().toLocaleLowerCase('ru');
 return nodes.filter(n=>(!room||n.room===room)&&(statusFilter==='all'||n.status===statusFilter)&&(!q||`${n.hostname} ${n.id} ${n.room}`.toLocaleLowerCase('ru').includes(q)));
}
function renderNodes(){
 const visible=visibleNodes(),ids=new Set(nodes.map(n=>n.id));
 for(const [id,entry] of cardCache){if(!ids.has(id)){entry.card.remove();cardCache.delete(id);}}
 for(const n of nodes){
  let e=cardCache.get(n.id);if(!e){e=createCard(n);cardCache.set(n.id,e);}
  e.host.textContent=n.hostname||n.id;
  e.meta.textContent=`${n.room||'—'} · ${shortArch(n.arch)} · up ${uptime(n.uptime_secs)}`;
  e.score.textContent=`${n.health_score??0}%`;e.score.dataset.status=n.status;
  const cpu=n.cpu_usage||0;setMetric(e.cpu,cpu,cpuLabel(cpu,n.cpu_freq_mhz),cpu>=70?'warning':'ok');
  const total=Math.max(1,n.ram_total_mb||1),used=Math.min(total,n.ram_used_mb||0),rp=used/total*100;
  setMetric(e.ram,rp,`${used} / ${total} МБ`,rp>=80?'warning':'ok');
  const free=n.disk_free_gb||0;setMetric(e.disk,Math.min(100,free),`${free.toFixed(1)} ГБ`,free<5?'critical':'ok');
  e.card.hidden=!visible.includes(n);
 }
 $('#nodesCount').textContent=nodes.length?`${visible.length} / ${nodes.length}`:'0';
 $('#empty').hidden=visible.length>0;
 $('#empty').textContent=nodes.length?'Ничего не найдено':'Нет данных телеметрии';
}
function eventParts(msg,id){
 const raw=msg||'';
 const match=/^(?:ПК|PC)(?:[-\s][A-Za-z0-9]+)+\s*:\s*/i.exec(raw);
 const node=match?match[0].replace(/:\s*$/,'').trim():id.replace(/^sim-pc-/i,'PC-').replace(/^pc-/i,'PC-');
 const text=(match?raw.slice(match[0].length):raw).replace(/\s*(?:,\s*)?\(?\d+\s*МБ\)?\s*$/i,'');
 return {node,text};
}
function renderEvents(items){
 const sig=items.map(e=>e.id).join(',');if(sig===eventSignature)return;
 eventSignature=sig;
 const box=$('#eventList');box.replaceChildren();
 if(!items.length){const p=document.createElement('p');p.className='event-msg';p.textContent='Событий пока нет.';box.append(p);return;}
 for(const e of items){
  const parts=eventParts(e.message||'',e.node_id||'');
  const row=document.createElement('div');row.className='event';
  row.append(icon(EVENT_ICON[e.event_type]||'history'));
  const body=document.createElement('div');
  const time=document.createElement('span');time.className='event-time';time.textContent=clock(e.created_at);
  const node=document.createElement('span');node.className='event-node';node.textContent=' · '+parts.node;
  const amount=e.amount_mb>0&&!parts.text.includes(`${e.amount_mb} МБ`)?` · ${e.amount_mb} МБ`:'';
  const msg=document.createElement('span');msg.className='event-msg';msg.textContent=' · '+parts.text+amount;
  body.append(time,node,msg);row.append(body);box.append(row);
 }
}
async function sendCommand(node,key,button){
 const payload=key==='SetQualityProfile'?{command:{type:'SetQualityProfile',profile:'low'}}:{command:key};
 const glyph=CARD_ACTIONS.find(a=>a[0]===key)[2],label=button.dataset.label;
 button.disabled=true;button.replaceChildren(icon('check'),document.createTextNode('Готово'));button.classList.add('sent');
 try{
  await api(`/api/nodes/${encodeURIComponent(node.id)}/command`,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload)});
  toast(`${node.hostname||node.id}: ${key}`);
  setTimeout(refresh,200);
 }catch(err){toast(err.message);}
 finally{setTimeout(()=>{button.disabled=false;button.replaceChildren(icon(glyph),document.createTextNode(label));button.classList.remove('sent');},1100);}
}
async function prepareRoom(){
 if(!room)return;
 const button=$('#prepare'),glyph=button.querySelector('svg'),label=button.querySelector('span').textContent;
 button.disabled=true;button.replaceChildren(icon('check'),document.createTextNode('Отправлено'));
 try{
  const res=await api(`/api/rooms/${encodeURIComponent(room)}/optimize`,{method:'POST'});
  toast(`Кабинет ${room}: CleanTemp + OptimizeMemory → ${res.queued} ПК`);
  setTimeout(refresh,200);
 }catch(err){toast(err.message);}
 finally{setTimeout(()=>{button.replaceChildren(glyph,document.createTextNode(label));updatePrepare();},1300);}
}
function syncTimer(){clearInterval(autoTimer);if($('#auto').getAttribute('aria-pressed')==='true')autoTimer=setInterval(refresh,3000);}
initTheme();
$('#theme').addEventListener('click',()=>applyTheme(document.documentElement.dataset.theme==='dark'?'light':'dark'));
$('#refresh').addEventListener('click',refresh);
$('#reconnect').addEventListener('click',()=>{online=false;refresh();});
$('#search').addEventListener('input',e=>{query=e.target.value;renderNodes();});
$('#status').addEventListener('click',e=>{
 const b=e.target.closest('[data-status]');if(!b)return;
 statusFilter=b.dataset.status;
 for(const item of $('#status').children){const sel=item===b;item.classList.toggle('selected',sel);item.setAttribute('aria-pressed',sel?'true':'false');}
 renderNodes();
});
$('#auto').addEventListener('click',()=>{
 const next=$('#auto').getAttribute('aria-pressed')!=='true';
 $('#auto').setAttribute('aria-pressed',next?'true':'false');syncTimer();if(next)refresh();
});
$('#prepare').addEventListener('click',prepareRoom);
updatePrepare();syncTimer();refresh();
