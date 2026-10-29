let range = '1h';
async function update() {
  try {
    const response = await fetch('api/metrics', { cache: 'no-store' });
    const data = await response.json();
    document.querySelector('#requests').textContent = data.requests.toLocaleString('en-US');
    document.querySelector('#latency').textContent = data.latency;
    document.querySelector('#cpu').textContent = data.cpu;
    document.querySelector('#memory').textContent = data.memory;
    document.querySelector('#cpu-meter').style.width = `${data.cpu}%`;
    document.querySelector('#uptime').textContent = `${data.uptime}s uptime`;
    document.querySelector('#service-port').textContent = `:${location.port || (location.protocol === 'https:' ? 443 : 80)}`;
    const multiplier = range === '24h' ? 1.25 : range === '7d' ? .8 : 1;
    const points = data.points.map((v, i) => [i / (data.points.length - 1) * 900, 205 - Math.min(195, v * multiplier * 1.55)]);
    const line = points.map(([x, y], i) => `${i ? 'L' : 'M'}${x.toFixed(1)},${y.toFixed(1)}`).join(' ');
    document.querySelector('#line').setAttribute('d', line);
    document.querySelector('#area').setAttribute('d', `${line} L900,210 L0,210 Z`);
    const [x, y] = points.at(-1);
    document.querySelector('#last-point').setAttribute('cx', x);
    document.querySelector('#last-point').setAttribute('cy', y);
  } catch { document.querySelector('.sidebar-bottom').textContent = 'Reconnecting to server…'; }
}
document.querySelector('#refresh').onclick = update;
document.querySelectorAll('[data-range]').forEach(button => button.onclick = () => { range = button.dataset.range; document.querySelectorAll('[data-range]').forEach(b => b.classList.toggle('selected', b === button)); update(); });
update(); setInterval(update, 3000);
