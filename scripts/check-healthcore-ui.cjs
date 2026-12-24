// Checks the compact HealthCore dashboard with a mock REST backend.
const {createRequire}=require('node:module');
const path=require('node:path');
const fs=require('node:fs');
const http=require('node:http');
const assert=require('node:assert/strict');
const bundled=createRequire(path.join(process.env.RUNTIME_NODE_MODULES||path.join(__dirname,'../site/node_modules'),'package.json'));
const {chromium}=bundled('playwright');
const root=path.resolve(__dirname,'..');
const out=path.join(root,'presentation','.build','app-previews');
const files={'/':'web/healthcore.html','/healthcore':'web/healthcore.html','/healthcore.html':'web/healthcore.html','/healthcore.js':'web/healthcore.js','/healthcore.css':'web/healthcore.css','/styles.css':'web/styles.css'};
const types={'.html':'text/html; charset=utf-8','.js':'text/javascript; charset=utf-8','.css':'text/css; charset=utf-8'};
const now=Math.floor(Date.now()/1000);
const nodes=[
 {id:'sim-pc-01',hostname:'PC-101-04',room:'101',arch:'x64',os_version:'Windows 10',cpu_usage:12,cpu_freq_mhz:3400,uptime_secs:129600,ram_total_mb:8192,ram_used_mb:3072,disk_free_gb:64.2,health_score:94,status:'ok',last_seen:now},
 {id:'sim-pc-02',hostname:'PC-101-05',room:'101',arch:'x86',os_version:'Windows 10',cpu_usage:62,cpu_freq_mhz:2600,uptime_secs:36000,ram_total_mb:4096,ram_used_mb:3100,disk_free_gb:6.4,health_score:53,status:'warning',last_seen:now},
 {id:'sim-pc-03',hostname:'PC-203-02',room:'203',arch:'x64',os_version:'Windows 10',cpu_usage:94,cpu_freq_mhz:1400,uptime_secs:864000,ram_total_mb:4096,ram_used_mb:3800,disk_free_gb:1.2,health_score:12,status:'critical',last_seen:now}
];
const events=[
 {id:4,node_id:'sim-pc-01',event_type:'optimize_memory',message:'PC-101-04: освобождено 680 МБ RAM',created_at:now,amount_mb:680},
 {id:3,node_id:'sim-pc-02',event_type:'clean_temp',message:'PC-101-05: очищено 340 МБ временных файлов',created_at:now,amount_mb:340},
 {id:2,node_id:'sim-pc-03',event_type:'status_change',message:'ok -> critical',created_at:now,amount_mb:0}
];
const requests=[];
const server=http.createServer((req,res)=>{
 let body='';req.on('data',c=>body+=c);req.on('end',()=>{
  const url=new URL(req.url,'http://127.0.0.1');
  res.setHeader('Content-Type','application/json; charset=utf-8');
  if(url.pathname==='/api/health'){res.end(JSON.stringify({ok:true,service:'omniview-healthcore',version:'0.7.0',arch:'x86_64',nodes_total:3,nodes_online:2,average_health:53,online_window_secs:300,freed_temp_mb:340,freed_ram_mb:680,simulated:true}));return;}
  if(url.pathname==='/api/nodes'){res.end(JSON.stringify({ok:true,nodes}));return;}
  if(url.pathname==='/api/events'){res.end(JSON.stringify({ok:true,events}));return;}
  if(req.method==='POST'&&/^\/api\/nodes\/.+\/command$/.test(url.pathname)){requests.push({path:url.pathname,body:JSON.parse(body||'{}')});res.end(JSON.stringify({ok:true,target:'sim-pc-01',queued:1}));return;}
  if(req.method==='POST'&&/^\/api\/rooms\/.+\/optimize$/.test(url.pathname)){requests.push({path:url.pathname,body:JSON.parse(body||'{}')});res.end(JSON.stringify({ok:true,room:decodeURIComponent(url.pathname.slice('/api/rooms/'.length,-'/optimize'.length)),queued:2,commands:['CleanTemp','OptimizeMemory']}));return;}
  const file=files[url.pathname];if(!file){res.writeHead(404);res.end();return;}
  res.setHeader('Content-Type',types[path.extname(file)]);res.end(fs.readFileSync(path.join(root,file)));
 });
});
(async()=>{
 for(const file of ['web/healthcore.html','web/healthcore.js','web/healthcore.css']){
  assert(!fs.readFileSync(path.join(root,file),'utf8').includes('googleapis'),'No external Google Fonts/CDN links');
 }
 fs.mkdirSync(out,{recursive:true});
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
 const localBrowser='C:/Program Files/BraveSoftware/Brave-Browser/Application/brave.exe';
 const browser=await chromium.launch({headless:true,executablePath:process.env.BROWSER_BINARY||(fs.existsSync(localBrowser)?localBrowser:undefined)});
 const errors=[];
 try{
  const page=await browser.newPage({viewport:{width:1440,height:900}});
  page.on('pageerror',e=>errors.push(e.message));
  await page.goto(`http://127.0.0.1:${server.address().port}/healthcore`);
  await page.waitForFunction(()=>document.querySelector('#sumTotal').textContent==='3');
  assert.equal(await page.locator('#sumOnline').textContent(),'2');
  assert.equal(await page.locator('#sumHealth').textContent(),'53%');
  assert.equal(await page.locator('#sumFreed').textContent(),'1\u00a0020 МБ');
  assert.equal(await page.locator('#link').getAttribute('data-online'),'true');
  assert.equal(await page.locator('#nodes .node:visible').count(),3);
  assert.equal(await page.locator('#eventList .event').count(),3);
  assert.equal(await page.locator('#rooms button').count(),3);
  assert.equal(await page.locator('.tb-label').count(),2);
  assert.equal(await page.locator('.tb-divider').count(),1);
  assert.equal(await page.locator('#nodes .node').first().locator('.meta').textContent(),'101 · x64 · up 1д 12ч');
  assert.equal(await page.locator('#nodes .node').first().locator('.tel-row').first().locator('span').last().textContent(),'12% · 3,4 ГГц');
  const barWidths=await page.locator('#nodes .node').first().locator('.tel-row .track').evaluateAll(els=>els.map(e=>Math.round(e.getBoundingClientRect().width)));
  assert.equal(new Set(barWidths).size,1,'Metric bars must be aligned to the same width');
  assert.equal(await page.locator('#eventList .event').first().locator('.event-msg').textContent(),' · освобождено 680 МБ RAM');
  assert.equal(await page.locator('select,input[type=checkbox]').count(),0,'No native select/checkbox');
  const geo=await page.locator('#nodes .node').first().evaluate(e=>{const s=getComputedStyle(e);return {radius:s.borderRadius,border:s.borderTopWidth,color:s.borderTopColor,height:document.querySelector('.kpi-item').getBoundingClientRect().height};});
  assert.equal(geo.radius,'14px');assert.equal(geo.border,'1px');assert.equal(geo.color,'rgb(31, 36, 45)');assert.equal(geo.height,74);
  const glyphs=await page.evaluate(()=>Array.from(document.querySelectorAll('svg.ms')).every(s=>s.getAttribute('viewBox')==='0 -960 960 960'&&s.getAttribute('fill')==='currentColor'));
  assert(glyphs,'All icons are official Material Symbols grid');
  await page.screenshot({path:path.join(out,'healthcore.png'),fullPage:true});
  await page.locator('#search').fill('PC-101-05');
  assert.equal(await page.locator('#nodes .node:visible').count(),1);
  await page.locator('#search').fill('');
  await page.locator('#rooms [data-room="101"]').click();
  assert.equal(await page.locator('#rooms [data-room="101"]').getAttribute('aria-pressed'),'true');
  assert.equal(await page.locator('#nodes .node:visible').count(),2);
  assert(await page.locator('#prepare').isEnabled());
  await page.locator('#status [data-status="warning"]').click();
  assert.equal(await page.locator('#nodes .node:visible').count(),1);
  await page.locator('#rooms [data-room=""]').click();
  await page.locator('#status [data-status="all"]').click();
  const first=page.locator('#nodes .node').first();
  assert.equal(await first.locator('.score').textContent(),'94%');
  await first.locator('[data-cmd="CleanTemp"]').click();
  assert.deepEqual(requests.at(-1),{path:'/api/nodes/sim-pc-01/command',body:{command:'CleanTemp'}});
  assert.equal(await first.locator('[data-cmd="CleanTemp"]').textContent(),'Готово');
  await first.locator('[data-cmd="OptimizeMemory"]').click();
  assert.deepEqual(requests.at(-1),{path:'/api/nodes/sim-pc-01/command',body:{command:'OptimizeMemory'}});
  await first.locator('[data-cmd="SetQualityProfile"]').click();
  assert.deepEqual(requests.at(-1),{path:'/api/nodes/sim-pc-01/command',body:{command:{type:'SetQualityProfile',profile:'low'}}});
  await page.locator('#rooms [data-room="101"]').click();
  await page.locator('#prepare').click();
  assert.equal(requests.at(-1).path,'/api/rooms/101/optimize');
  await page.waitForFunction(()=>document.querySelector('#toast').textContent.includes('CleanTemp + OptimizeMemory'));
  await page.locator('#auto').click();
  assert.equal(await page.locator('#auto').getAttribute('aria-pressed'),'false');
  // Let deferred refreshes from command feedback settle before simulating an outage.
  await page.waitForTimeout(1500);
  await page.route('**/api/health',route=>route.abort());
  await page.locator('#refresh').click();
  await page.locator('#reconnect').waitFor({state:'visible'});
  assert((await page.locator('#offline').textContent()).includes('--simulate-school 20'));
  await page.unroute('**/api/health');
  await page.locator('#reconnect').click();
  await page.waitForFunction(()=>document.querySelector('#offline').hidden);
  await page.locator('#theme').click();
  assert.equal(await page.locator('html').getAttribute('data-theme'),'light');
  assert(await page.locator('#darkIcon').isVisible());
  await page.setViewportSize({width:820,height:600});
  assert(!await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),'Horizontal overflow at 820px');
  await page.setViewportSize({width:390,height:844});
  assert(!await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),'Horizontal overflow at 390px');
  assert.deepEqual(errors,[]);
  fs.writeFileSync(path.join(out,'healthcore-ui-check.json'),JSON.stringify({ok:true,checks:['summary','compact geometry','material symbols','offline assets','search','room tabs','status segment','auto switch','nodes','events','commands','room optimize','offline banner','reconnect','theme','responsive'],errors},null,2));
  console.log('HealthCore compact dashboard checks passed. Preview: '+path.join(out,'healthcore.png'));
 }finally{await browser.close();server.close();}
})().catch(e=>{console.error(e);server.close();process.exitCode=1;});
