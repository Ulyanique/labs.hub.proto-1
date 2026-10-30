const canvas = document.querySelector('#canvas');
const ctx = canvas.getContext('2d');
let width, height, time = 0, paused = false, seed = 0, mouseX = 0, mouseY = 0, targetX = 0, targetY = 0;
function resize() { const rect = canvas.getBoundingClientRect(); const dpr = Math.min(devicePixelRatio || 1, 2); width = rect.width; height = rect.height; canvas.width = width * dpr; canvas.height = height * dpr; ctx.setTransform(dpr, 0, 0, dpr, 0, 0); }
new ResizeObserver(resize).observe(canvas);
canvas.addEventListener('pointermove', event => { const rect = canvas.getBoundingClientRect(); targetX = (event.clientX - rect.left) / width - .5; targetY = (event.clientY - rect.top) / height - .5; document.querySelector('#coordinate').textContent = `X ${targetX.toFixed(2)} / Y ${targetY.toFixed(2)}`; });
canvas.addEventListener('pointerleave', () => { targetX = 0; targetY = 0; });
document.querySelector('#motion').onclick = event => { paused = !paused; event.target.textContent = paused ? 'Resume' : 'Pause'; };
document.querySelector('#regenerate').onclick = () => { seed += .73; time += 8; };
function project(x, y, z, rotation) {
  const a = rotation + mouseY * .3, b = .55 + mouseX * .4;
  const xx = x * Math.cos(a) - z * Math.sin(a), zz = x * Math.sin(a) + z * Math.cos(a);
  const yy = y * Math.cos(b) - zz * Math.sin(b), z2 = y * Math.sin(b) + zz * Math.cos(b);
  const perspective = 3.8 / (4.5 + z2);
  const scale = Math.min(width * .31, height * .59);
  return [width * .62 + xx * scale * perspective, height * .51 + yy * scale * perspective, z2];
}
function draw() {
  ctx.clearRect(0, 0, width, height); mouseX += (targetX - mouseX) * .035; mouseY += (targetY - mouseY) * .035;
  if (!paused) time += .0022;
  const rotation = time * .14 + seed;
  const lines = 68, segments = 170;
  for (let line = 0; line < lines; line++) {
    const v = line / lines * Math.PI * 2;
    ctx.beginPath();
    for (let step = 0; step <= segments; step++) {
      const u = step / segments * Math.PI * 2;
      const radius = 1.08 + .37 * Math.cos(v);
      const twist = v + .24 * Math.sin(u * 3 + time + seed);
      const x = radius * Math.cos(u), y = radius * Math.sin(u), z = .48 * Math.sin(twist) + .14 * Math.cos(u * 2 + v);
      const [sx, sy] = project(x, y, z, rotation);
      step ? ctx.lineTo(sx, sy) : ctx.moveTo(sx, sy);
    }
    ctx.strokeStyle = `rgba(53,58,44,${.24 + .21 * (Math.sin(v) + 1) / 2})`;
    ctx.lineWidth = .65; ctx.stroke();
  }
  for (let line = 0; line < 28; line++) {
    const u = line / 28 * Math.PI * 2;
    ctx.beginPath();
    for (let step = 0; step <= 100; step++) {
      const v = step / 100 * Math.PI * 2;
      const radius = 1.08 + .37 * Math.cos(v), twist = v + .24 * Math.sin(u * 3 + time + seed);
      const [sx, sy] = project(radius * Math.cos(u), radius * Math.sin(u), .48 * Math.sin(twist) + .14 * Math.cos(u * 2 + v), rotation);
      step ? ctx.lineTo(sx, sy) : ctx.moveTo(sx, sy);
    }
    ctx.strokeStyle = 'rgba(65,70,53,.17)'; ctx.lineWidth = .55; ctx.stroke();
  }
  const [x, y] = project(1.42 * Math.cos(time + .5), 1.42 * Math.sin(time + .5), .25, rotation);
  ctx.beginPath(); ctx.arc(x, y, 5, 0, Math.PI * 2); ctx.fillStyle = '#b57951'; ctx.fill();
  ctx.beginPath(); ctx.arc(x, y, 12, 0, Math.PI * 2); ctx.strokeStyle = '#b5795140'; ctx.lineWidth = 1; ctx.stroke();
  requestAnimationFrame(draw);
}
resize(); draw();
