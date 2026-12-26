#!/usr/bin/env node
import {chromium} from 'playwright';
import fs from 'node:fs/promises';
import assert from 'node:assert/strict';

const base = process.env.WALLOS_UPSTREAM_TEST_URL;
const fixture = JSON.parse(await fs.readFile(process.env.WALLOS_UPSTREAM_FIXTURE_FILE, 'utf8'));
const key = JSON.parse(await fs.readFile(process.env.WALLOS_AGENT_TEST_KEY_FILE, 'utf8')).token;
const browser = await chromium.launch({headless:true});
try {
  const page = await browser.newPage({viewport:{width:1366,height:768},serviceWorkers:'block'});
  const errors = [];
  page.on('pageerror', e=>errors.push(e.message));
  page.setDefaultTimeout(7500);
  await page.context().addCookies([{name:'PHPSESSID',value:fixture.sessions['1'].id,url:base}]);
  const tool = async (name,args={})=>{
    const response = await page.request.post(base+'/api/agent/v1/index.php',{
      headers:{Authorization:'Bearer '+key},data:{tool:name,arguments:args},
    });
    assert.equal(response.status(),200);
    return (await response.json()).result;
  };
  assert.equal((await tool('wallos_context')).account.username,'agent-ui-test');
  const current = new Date().getUTCFullYear();
  for (let i=0;i<5;i++) {
    await tool('wallos_subscriptions_create',{
      data:{name:'Sample <entry> & '+i+' – '+('Long title '.repeat(5)),price:11*(i+1),currency_id:i%2?100:101,
        start_date:(current-5+i)+'-01-01',next_payment:(current+1)+'-01-01',cycle:i%2?4:3,
        frequency:1,payer_user_id:100,category_id:100,payment_method_id:100,auto_renew:i!==2},
      request_id:'graph-'+crypto.randomUUID(),
    });
  }
  const summary=await tool('wallos_statistics_summary');
  assert.equal(summary.active_recurring,5);
  assert.equal(summary.monthly_price_histogram.reduce((a,b)=>a+b.y,0),5);
  assert.equal(summary.new_by_start_year.length,5);
  for(const width of [1366,390]){
    await page.setViewportSize({width,height:810});
    await page.goto(base+'/stats.php',{waitUntil:'networkidle'});
    await page.locator('#stats-history').waitFor();
    assert.equal(await page.locator('[data-stat=manual_renewals] span').first().innerText(),'1');
    for (const id of ['rollingProjectionChart','cycleSplitChart','currencySplitChart','priceHistogramChart','newPerYearChart','lifetimeSpendChart']){
      const box=page.locator('#'+id);
      await box.scrollIntoViewIfNeeded();
      await page.waitForFunction(id=>window.Chart?.getChart(id)?.chartArea?.width>10,id);
      const chart=await box.evaluate(canvas=>{
        const values=Chart.getChart(canvas);
        return {bars:values.data.datasets[0].data,w:canvas.getBoundingClientRect().width,rows:canvas.closest('.graph').querySelectorAll('tbody tr').length};
      });
      assert(chart.w>100&&chart.w<=width);
      assert.equal(chart.bars.length,chart.rows);
      if (id==='lifetimeSpendChart'){
        assert.deepEqual(chart.bars,summary.lifetime_estimate_top.map(point=>point.y));
        await box.locator('../..').locator('summary').click();
        assert.equal(await page.locator('table entry').count(),0);
      }
    }
    assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1));
  }
  assert.deepEqual(errors,[]);
  console.log('PASS: Statistics charts, accessible values and agent estimates agree across desktop and phone layouts.');
} finally {
  await browser.close();
}
