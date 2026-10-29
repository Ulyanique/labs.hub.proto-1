const letters = document.querySelector('#letters');
const weight = document.querySelector('#weight'), size = document.querySelector('#size'), tracking = document.querySelector('#tracking');
function update() {
  letters.style.fontWeight = weight.value;
  letters.style.fontSize = `${Math.min(Number(size.value), innerWidth * .4)}px`;
  letters.style.letterSpacing = `${Number(tracking.value) / 100}em`;
  document.querySelector('#weight-value').textContent = weight.value;
  document.querySelector('#size-value').textContent = `${size.value} PX`;
  document.querySelector('#tracking-value').textContent = `${(Number(tracking.value) / 100).toFixed(2)} EM`;
  document.querySelector('#font-name').textContent = `GROTESK / ${Number(weight.value) >= 650 ? 'BOLD' : Number(weight.value) <= 300 ? 'LIGHT' : 'REGULAR'}`;
  try { localStorage.setItem('type-study', JSON.stringify({ weight: weight.value, size: size.value, tracking: tracking.value, text: letters.textContent, theme: document.body.dataset.theme || 'lilac' })); } catch {}
}
[weight, size, tracking].forEach(input => input.oninput = update);
letters.oninput = () => { if (letters.textContent.length > 12) letters.textContent = letters.textContent.slice(0, 12); update(); };
letters.onkeydown = event => { if (event.key === 'Enter') { event.preventDefault(); letters.blur(); } };
function theme(name) { document.body.dataset.theme = name; document.querySelectorAll('.swatch').forEach(button => button.classList.toggle('active', button.dataset.theme === name)); document.querySelector('#color-value').textContent = { lilac: '01 / LILAC', paper: '02 / PAPER', citrus: '03 / CITRUS', night: '04 / NIGHT' }[name]; update(); }
document.querySelectorAll('.swatch').forEach(button => button.onclick = () => theme(button.dataset.theme));
const compositions = ['Aa', 'Rr', 'Gg', '&!', 'Type', 'Oh!']; let composition = 0;
document.querySelector('#shuffle').onclick = () => { composition = (composition + 1) % compositions.length; letters.textContent = compositions[composition]; weight.value = [400, 700, 300, 900, 500, 600][composition]; update(); };
document.querySelector('#reset').onclick = () => { weight.value = 400; size.value = 240; tracking.value = -6; letters.textContent = 'Aa'; theme('lilac'); };
window.addEventListener('resize', update);
try { const saved = JSON.parse(localStorage.getItem('type-study') || 'null'); if (saved) { weight.value = saved.weight; size.value = saved.size; tracking.value = saved.tracking; letters.textContent = saved.text; theme(saved.theme); } } catch {}
update();
