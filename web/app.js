"use strict";
const $=s=>document.querySelector(s);const $$=s=>Array.from(document.querySelectorAll(s));
let state=null,view="class",filter="all",selected=null,lastNotice=0,toastTimer,settingsFilled=false,hcChecked="",hcDebounce;
const cardNodes=new Map();
const reducedMotion=window.matchMedia('(prefers-reduced-motion: reduce)');
function applyMotion(){const mode=state?.prefs.animations!==false&&!reducedMotion.matches?'on':'off';if(document.documentElement.dataset.motion===mode)return;document.documentElement.dataset.motion=mode;if(mode==='off')document.getAnimations().forEach(a=>a.cancel());}
reducedMotion.addEventListener('change',applyMotion);
function send(action,fields={}){if(!window.ipc){toast("Открой интерфейс через OmniView.exe");return;}window.ipc.postMessage(JSON.stringify({action,...fields}));}
function toast(text){$('#toast').textContent=text;$('#toast').hidden=false;clearTimeout(toastTimer);toastTimer=setTimeout(()=>$('#toast').hidden=true,Math.min(60,Math.max(5,Number(state?.prefs.notification_seconds)||9))*1000);}
function initials(name){return name.trim().split(/\s+/).slice(0,2).map(x=>x[0]||'').join('').toUpperCase();}
function showView(next){view=next;settingsFilled=false;hcChecked="";render();}
function fillSettings(){const f=$('#settingsForm');for(const k of ['name','class_name','host','theme'])f.elements[k].value=state.prefs[k];f.elements.auto_updates.checked=state.prefs.auto_updates!==false;f.elements.preview_updates.checked=state.prefs.preview_updates===true;f.elements.auto_quality.checked=state.prefs.auto_quality!==false;f.elements.low.disabled=f.elements.auto_quality.checked;f.elements.low.checked=state.prefs.low;f.elements.animations.checked=state.prefs.animations!==false;f.elements.notification_seconds.value=state.prefs.notification_seconds??9;$('#hcUrl').value=state.prefs.healthcore_url||'http://127.0.0.1:8787';$('#hcRoom').value=state.prefs.healthcore_room||'101';settingsFilled=true;}
function hcFields(){return {url:$('#hcUrl').value.trim(),room:$('#hcRoom').value.trim()};}
function hcKey(){return `${view}|${$('#hcUrl').value}|${$('#hcRoom').value}`;}
function checkHealthCore(notify=false){hcChecked=hcKey();send('healthcore_check',{...hcFields(),notify});}
function scheduleHealthCoreCheck(){clearTimeout(hcDebounce);hcDebounce=setTimeout(()=>{if(view==='settings')checkHealthCore();},700);}
function videoQualityText(quality,active){
 if(state.prefs.auto_quality===false)return state.prefs.low?'Экономный режим: кадр до 640 px раз в 5 секунд.':'Показ: до 1280 px, до 4 кадров/с. Без звука.';
 if(!active)return 'Автоматическое качество: подбор начнётся при показе экрана.';
 if(quality?.error)return 'Не удалось получить кадр. Повторяем попытку: '+quality.error;
 if(!quality)return 'Автоматически подбираем качество по нагрузке ПК и соединению.';
 const fps=(1000/Math.max(250,quality.interval_ms||800)).toLocaleString('ru',{maximumFractionDigits:1});
 return `Авто: до ${quality.width} px, до ${fps} кадр/с. ${quality.reason||'Учитываем нагрузку ПК и соединение'}.`;
}
function peerStatus(p){return !p.online?'Не в сети':p.help?'Нужна помощь':p.sharing?'Экран доступен':'В сети. Экран не передаётся';}
function createCard(p){const node=document.createElement('button');node.className='card';node.type='button';node.dataset.id=p.id;
 const preview=document.createElement('div');preview.className='preview';const image=document.createElement('img');image.hidden=true;image.alt='Экран ученика';const initial=document.createElement('span');initial.className='initials';preview.append(image,initial);
 const info=document.createElement('div');info.className='card-info';const name=document.createElement('strong');name.className='card-name';const machine=document.createElement('span');machine.className='card-machine';const status=document.createElement('span');status.className='card-status';info.append(name,machine,status);node.append(preview,info);
 node.addEventListener('click',()=>{selected=node.dataset.id;updateDetails();$('#studentPanel').showModal();});$('#cards').append(node);return {node,image,initial,name,machine,status,seq:0};
}
function renderCards(){const peers=state.teacher?.peers||[],query=$('#search').value.trim().toLocaleLowerCase('ru');const ids=new Set(peers.map(p=>p.id));let shown=0;
 for(const [id,c]of cardNodes){if(!ids.has(id)){c.node.remove();cardNodes.delete(id);}}
 for(const p of peers){let c=cardNodes.get(p.id);if(!c){c=createCard(p);cardNodes.set(p.id,c);}c.name.textContent=p.name||p.machine;c.machine.textContent=p.machine;c.initial.textContent=initials(p.name||p.machine);c.status.textContent=peerStatus(p);c.node.classList.toggle('needs-help',p.help&&p.online);c.node.classList.toggle('selected',p.id===selected);
  if(p.online&&p.sharing&&p.frame){if(c.seq!==p.frame.seq){c.image.src='preview/student/'+encodeURIComponent(p.id)+'/'+p.frame.seq;c.seq=p.frame.seq;}c.image.hidden=false;c.initial.hidden=true;}else{c.image.hidden=true;c.image.removeAttribute('src');c.seq=0;c.initial.hidden=false;}
  const matches=(!query||(p.name+' '+p.machine).toLocaleLowerCase('ru').includes(query))&&(filter==='all'||filter==='online'&&p.online||filter==='offline'&&!p.online||filter==='help'&&p.online&&p.help||filter==='sharing'&&p.online&&p.sharing);c.node.hidden=!matches;if(matches)shown++;
 }
 $('#shownCount').textContent=peers.length?`Показано ${shown} из ${peers.length}`:'Участников пока нет';$('#empty').hidden=shown>0;$('#emptyTitle').textContent=peers.length?'Ничего не найдено':'Здесь появится твой класс';$('#emptyBody').textContent=peers.length?'Измени поиск или фильтр.':'Открой класс и передай код ученикам. На их компьютерах запусти OmniView Student.';
 if(selected)updateDetails();
}
function updateDetails(){const p=state.teacher?.peers.find(p=>p.id===selected);if(!p){if($('#studentPanel').open)$('#studentPanel').close();selected=null;return;}$('#detailName').textContent=p.name;$('#detailStatus').textContent=p.machine+' · '+peerStatus(p);$('#ackHelp').disabled=!p.online||!p.help;$('#detailMessageForm button').disabled=!p.online;
 const image=$('#detailScreen');if(p.online&&p.sharing&&p.frame){if(image.dataset.seq!==String(p.frame.seq)||image.dataset.peer!==p.id){image.src='preview/student/'+encodeURIComponent(p.id)+'/'+p.frame.seq;image.dataset.seq=p.frame.seq;image.dataset.peer=p.id;}image.hidden=false;$('#detailEmpty').hidden=true;}else{image.hidden=true;image.removeAttribute('src');image.dataset.seq='';$('#detailEmpty').hidden=false;}$('#expandScreen').disabled=image.hidden;
}
function renderMessages(el,messages){const signature=JSON.stringify(messages.map(m=>[m.at,m.from,m.text]));if(el.dataset.signature===signature)return;el.dataset.signature=signature;el.replaceChildren();
 if(!messages.length){const p=document.createElement('p');p.className='small muted';p.textContent='Сообщений пока нет.';el.append(p);return;}
 for(const m of messages.slice(-40)){const item=document.createElement('div');item.className='message-item';const who=document.createElement('strong');who.textContent=m.from;const time=document.createElement('small');time.textContent=new Date(m.at).toLocaleTimeString('ru',{hour:'2-digit',minute:'2-digit'});const body=document.createElement('p');body.textContent=m.text;item.append(who,time,body);el.append(item);}el.scrollTop=el.scrollHeight;
}
function render(){if(!state)return;const student=state.role==='student',t=state.teacher,live=Boolean(t?.active),s=state.student;
 const u=state.updates?.status;$('#updateStatus').textContent=u?.message||'Обновления ещё не проверялись';$('#commitInfo').textContent=u?.commit?`Последний коммит ${u.commit.slice(0,7)}: ${u.commit_title}`:'';$('#checkUpdates').disabled=Boolean(u?.busy);$('#downloadUpdate').hidden=!u?.available||u?.prepared;$('#downloadUpdate').disabled=Boolean(u?.busy);$('#installUpdate').hidden=!u?.prepared;$('#installUpdate').disabled=Boolean(live||s?.connected||s?.connecting);$('#storageInfo').textContent=state.portable?'Portable: настройки и отчёты сохраняются в папке data рядом с программой.':'Настройки сохраняются в профиле Windows. Для portable создай пустой portable.flag рядом с EXE.';
 applyMotion();document.documentElement.dataset.theme=state.prefs.theme;$('#boot').hidden=true;
 $('#buildInfo').textContent=`OmniView ${state.version} · ${state.arch==='x86'?'32':state.arch==='x86_64'?'64':'—'} бит`;
 $('#teacherView').hidden=view!=='class'||student;$('#studentView').hidden=view!=='class'||!student;$('#settingsView').hidden=view!=='settings';$('#guideView').hidden=view!=='guide';
 $$('.nav').forEach(b=>b.classList.toggle('active',b.dataset.view===view));$('#breadcrumb').textContent=view==='settings'?'Настройки':view==='guide'?'Подключение':view==='lesson'?'Задания':student?'Ученик':'Класс';$('#search').parentElement.hidden=student||view!=='class';$('#navClass').textContent=student?'Твой класс':'Обзор класса';
 $('.brand small').textContent=state.version;$('#sideClass').textContent=state.prefs.class_name;$('#sideStatus').textContent=student?(s?.connected?'Подключён':s?.connecting?'Подключение…':'Вне класса'):live?'Класс открыт':'Сеанс не открыт';$('#profileName').textContent=state.prefs.name;$('#avatar').textContent=initials(state.prefs.name);$('#profileRole').textContent=student?'Ученик':'Преподаватель';$('#switchRole').textContent=student?'Перейти в режим учителя':'Перейти в режим ученика';$('#switchRole').disabled=live||s?.connected||s?.connecting;
 $('#qualityHint').textContent=videoQualityText(t?.video_quality,Boolean(t?.broadcasting));
 $('#shareQualityHint').textContent=videoQualityText(s?.video_quality,Boolean(s?.sharing));
 $('#videoQualityStatus').textContent=videoQualityText(student?s?.video_quality:t?.video_quality,Boolean(student?s?.sharing:t?.broadcasting));
 if(view==='settings'&&!settingsFilled)fillSettings();$('#exportResult').hidden=!state.export_file;$('#exportPath').value=state.export_file||'';
  const hc=state.healthcore||{};$('#hcStatus').dataset.online=hc.online?'true':'false';$('#hcStatusText').textContent=hc.message||'Связь не проверялась';
  if(view==='settings'&&hcKey()!==hcChecked)checkHealthCore();
 if(!student){$('#classTitle').textContent=state.prefs.class_name;$('#passwordLabel').hidden=live;$('#classToggle').textContent=live?'Завершить класс':'Открыть класс';$('#classToggle').classList.toggle('danger',live);$('#classToggle').classList.toggle('primary',!live);$('#inviteBox').hidden=!live;$('#invite').value=t?.invite||'';$('#listenAddress').textContent=t?.address||'';$('#sessionTag').textContent=live?'КЛАСС ОТКРЫТ':'КЛАСС';
  const peers=t?.peers||[],online=peers.filter(p=>p.online);$('#onlineCount').textContent=online.length;$('#helpCount').textContent=online.filter(p=>p.help).length;$('#shareCount').textContent=online.filter(p=>p.sharing).length;
  $('#messageAll').disabled=!live||!online.length;$('#broadcastButton').disabled=!live;$('#exportButton').disabled=!live;$('#broadcastLabel').textContent=t?.broadcasting?'Остановить мой показ':'Показать мой экран';$('#broadcastButton').classList.toggle('primary',Boolean(t?.broadcasting));renderCards();renderMessages($('#teacherLog'),t?.log||[]);
 }else{
  const connected=Boolean(s?.connected),busy=Boolean(s?.connecting);$('#studentStatus').textContent=s?.status||'Для подключения нужен код от преподавателя.';$('#joinForm').hidden=connected||busy;$('#studentConnected').hidden=!connected;$('#leaveButton').hidden=!connected&&!busy;
  $('#shareToggle').checked=Boolean(s?.sharing);$('#sharingStatus').textContent=s?.sharing?'Твой экран виден учителю':'Твой экран не передаётся';$('#helpButton').textContent=s?.help?'Запрос помощи отправлен':'Нужна помощь';$('#helpButton').disabled=Boolean(s?.help);renderMessages($('#studentLog'),s?.messages||[]);
  const image=$('#teacherScreen');if(connected&&s?.broadcasting&&s?.broadcast){if(image.dataset.seq!==String(s.broadcast.seq)){image.src='preview/teacher/'+s.broadcast.seq;image.dataset.seq=s.broadcast.seq;}image.hidden=false;$('#noBroadcast').hidden=true;}else{image.hidden=true;image.removeAttribute('src');image.dataset.seq='';$('#noBroadcast').hidden=false;}
 }
}
const originalRender=render;render=function(){originalRender();if(typeof renderLesson==='function')renderLesson();};
window.receiveState=next=>{const first=!state;state=next;if(first)$('#studentName').value=state.prefs.name;render();if(next.notice.id&&next.notice.id!==lastNotice){lastNotice=next.notice.id;toast(next.notice.text);if(next.notice.text.startsWith('Сообщение передано')){$('#messageDialog').close();$('#classMessage').value='';$('#detailMessage').value='';}if(next.notice.text==='Настройки сохранены')settingsFilled=false;}};
$$('[data-view]').forEach(b=>b.addEventListener('click',()=>showView(b.dataset.view)));$$('[data-close]').forEach(b=>b.addEventListener('click',()=>$('#'+b.dataset.close).close()));
$('#search').addEventListener('input',()=>state&&renderCards());$('#filters').addEventListener('click',e=>{const b=e.target.closest('[data-filter]');if(!b)return;filter=b.dataset.filter;$$('[data-filter]').forEach(x=>x.classList.toggle('selected',x===b));if(state)renderCards();});
$('#classToggle').addEventListener('click',()=>send(state.teacher?.active?'end_class':'start_class',{password:$('#classPassword').value}));$('#switchRole').addEventListener('click',()=>{selected=null;showView('class');send('role',{role:state.role==='student'?'teacher':'student'});});
$('#copyInvite').addEventListener('click',async()=>{try{await navigator.clipboard.writeText($('#invite').value);toast('Код скопирован');}catch{const input=$('#invite');input.focus();input.select();if(document.execCommand('copy'))toast('Код скопирован');else toast('Выдели и скопируй код сочетанием Ctrl+C');}});
$('#themeButton').addEventListener('click',()=>state&&send('save_settings',{prefs:{...state.prefs,theme:state.prefs.theme==='dark'?'light':'dark'}}));$('#messageAll').addEventListener('click',()=>{$('#messageDialog').showModal();$('#classMessage').focus();});$('#broadcastButton').addEventListener('click',()=>send('broadcast',{on:!state.teacher?.broadcasting}));$('#exportButton').addEventListener('click',()=>send('export'));
$('#settingsForm').addEventListener('submit',e=>{e.preventDefault();const f=e.currentTarget;send('save_settings',{prefs:{name:f.elements.name.value,class_name:f.elements.class_name.value,host:f.elements.host.value,theme:f.elements.theme.value,auto_quality:f.elements.auto_quality.checked,low:f.elements.low.checked,animations:f.elements.animations.checked,notification_seconds:Number(f.elements.notification_seconds.value),auto_updates:f.elements.auto_updates.checked,preview_updates:f.elements.preview_updates.checked,healthcore_url:$('#hcUrl').value.trim(),healthcore_room:$('#hcRoom').value.trim()}});});
$('#hcCheck').addEventListener('click',()=>checkHealthCore(true));$('#hcOpen').addEventListener('click',()=>{hcChecked=hcKey();send('healthcore_open',hcFields());});$('#hcUrl').addEventListener('input',scheduleHealthCoreCheck);$('#hcRoom').addEventListener('input',scheduleHealthCoreCheck);
$('#settingsForm [name="auto_quality"]').addEventListener('change',e=>{$('#settingsForm').elements.low.disabled=e.target.checked;});
$('#joinForm').addEventListener('submit',e=>{e.preventDefault();send('join',{name:$('#studentName').value,code:$('#joinCode').value,password:$('#joinPassword').value});});$('#leaveButton').addEventListener('click',()=>send('leave'));$('#shareToggle').addEventListener('change',e=>send('share',{on:e.target.checked}));$('#helpButton').addEventListener('click',()=>send('help'));
$('#studentMessageForm').addEventListener('submit',e=>{e.preventDefault();send('student_message',{text:$('#studentMessage').value});});$('#messageForm').addEventListener('submit',e=>{e.preventDefault();send('send_message',{target:'all',text:$('#classMessage').value});});$('#detailMessageForm').addEventListener('submit',e=>{e.preventDefault();send('send_message',{target:selected,text:$('#detailMessage').value});});$('#ackHelp').addEventListener('click',()=>send('ack_help',{id:selected}));$('#expandScreen').addEventListener('click',()=>$('#studentPanel').classList.toggle('expanded'));
$('#fullscreenTeacher').addEventListener('click',()=>{const el=$('#teacherScreen');if(!el.hidden)el.requestFullscreen().catch(()=>toast('Не удалось открыть полноэкранный показ'));});
$('#today').textContent=new Date().toLocaleDateString('ru',{day:'numeric',month:'short'});
send('ready');setTimeout(()=>{if(!state)$('#boot').textContent='Не удалось загрузить программу. Закрой окно и запусти OmniView.exe повторно.';},7000);

$('#checkUpdates').addEventListener('click',()=>{send('check_updates');$('#checkUpdates').disabled=true;});
$('#downloadUpdate').addEventListener('click',()=>{send('download_update');$('#downloadUpdate').disabled=true;});
$('#installUpdate').addEventListener('click',()=>send('install_update'));
