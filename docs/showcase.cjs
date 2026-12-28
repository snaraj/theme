// README.md → docs/showcase.png. Rerun on every change to the CLI or preview.
// Build with cargo build --locked, then run node docs/showcase.cjs from the root
// with local Playwright and Chromium. Review the result and the README commands
// together. Commit changed files in the same PR. Older views belong to older tags.
// Use --check on the same browser, OS and fonts to compare without writing.
const {chromium} = require('playwright');
const {execFileSync} = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const assert = require('node:assert/strict');

async function capture() {
  assert(process.argv.length === 2 || (process.argv.length === 3 && process.argv[2] === '--check'));
  const target = path.join(__dirname, 'showcase.png');
  assert(fs.readFileSync(path.join(__dirname, '../README.md'), 'utf8').includes('](docs/showcase.png)'));
  const browser = await chromium.launch({headless:true, chromiumSandbox:true});
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'theme-preview-'));
  try {
    const page = await browser.newPage({viewport:{width:990,height:372}, deviceScaleFactor:2});
    await page.route('**/*', route => route.abort());
    await page.setContent('<style>body{margin:0;background:#121525;color:#f7f2e9;display:flex;align-items:center;gap:38px}pre{font:21px/1.6 monospace;margin:0}b{color:#ffb071}</style><canvas width="416" height="372"></canvas><pre></pre>');
    // The left panel is the actual input to the CLI, drawn in a disposable home.
    await page.evaluate(() => {
      const c = document.querySelector('canvas').getContext('2d');
      const sky = c.createLinearGradient(0,0,0,262);
      ['#292b61','#8266ad','#f68989','#ffbb69'].forEach((s,i)=>sky.addColorStop(i/3,s));
      c.fillStyle = sky;
      c.fillRect(0,0,416,372);
      c.fillStyle = '#fff0b4';
      c.beginPath(); c.arc(244,150,65,0,2*Math.PI); c.fill();
      for (const [i,tone] of ['#a45180','#683f79','#383367','#1b2041'].entries()) {
        c.fillStyle = tone;
        c.beginPath(); c.moveTo(0,372);
        for (let x=0;x<=416;x++)
          c.lineTo(x,184+44*i+33*Math.sin(x/62+i*2)+8*Math.sin(x/21+i)+4*Math.sin(x/8));
        c.lineTo(416,372); c.fill();
      }
    });
    await page.locator('canvas').screenshot({path:path.join(dir,'blue-hour.png')});
    const args = ['preview','blue-hour.png'];
    const output = execFileSync(path.join(__dirname, '../target/debug/theme'),args,{cwd:dir,encoding:'utf8',
      env:{HOME:dir,PATH:'/usr/bin:/bin',COLUMNS:'34',THEME_NO_APPLY:'1',THEME_WALLPAPER_DIR:dir}});
    assert(output.includes('blue-hour') && output.includes('COLORSCHEME'));
    await page.evaluate(({args,output})=>{
      const pre = document.querySelector('pre');
      const prompt = document.createElement('b');
      prompt.textContent = '$ theme '+args.join(' ')+'\n\n';
      pre.append(prompt);
      const parts = output.split(/\x1b\[48;2;(\d+);(\d+);(\d+)m( +)\x1b\[0m/);
      if (parts.length!==81) throw Error('Review the 16 swatches');
      for (let i=0;i<parts.length;i+=5) {
        if (/[^\x20-\x7e\n]/.test(parts[i])) throw Error('Unexpected terminal control');
        pre.append(parts[i]);
        if (i+1===parts.length) break;
        const span=document.createElement('span');
        span.style.background='rgb('+parts.slice(i+1,i+4).join(',')+')';
        span.textContent=parts[i+4]; pre.append(span);
      }
      if (document.body.scrollWidth>innerWidth || pre.offsetHeight>innerHeight)
        throw Error('Check the capture layout');
    },{args,output});
    const image = await page.screenshot();
    if (process.argv[2] === '--check') {
      assert(image.equals(fs.readFileSync(target)), 'Review docs/showcase.png and README.md');
    } else {
      fs.writeFileSync(target, image);
    }
  } finally {
    await browser.close();
    fs.rmSync(dir,{recursive:true,force:true});
  }
}
capture().catch(error=>{console.error(error.message);process.exitCode=1});
