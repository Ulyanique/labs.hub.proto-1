const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');
const port = Number(process.env.PORT || 5101);
const started = Date.now();
let requests = 1284;
const server = http.createServer((req, res) => {
  const pathname = new URL(req.url, 'http://localhost').pathname;
  if (pathname === '/api/metrics') {
    requests++;
    const t = (Date.now() - started) / 1000;
    const points = Array.from({ length: 48 }, (_, i) => Math.round(42 + 17 * Math.sin(i * .22 + t * .12) + 9 * Math.sin(i * .7 + t * .05) + i * .65));
    res.writeHead(200, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
    return res.end(JSON.stringify({ requests, latency: Math.round(23 + 4 * Math.sin(t * .2)), uptime: Math.floor(t), points, cpu: (12.4 + Math.sin(t * .15) * 2).toFixed(1), memory: '84.2', status: 'healthy' }));
  }
  const file = pathname === '/' ? 'index.html' : pathname.slice(1);
  const root = __dirname;
  const resolved = path.resolve(root, file);
  if (!resolved.startsWith(root + path.sep) || !fs.existsSync(resolved) || !fs.statSync(resolved).isFile()) { res.writeHead(404); return res.end('Not found'); }
  const types = { '.html': 'text/html; charset=utf-8', '.css': 'text/css', '.js': 'text/javascript' };
  res.writeHead(200, { 'Content-Type': types[path.extname(resolved)] || 'application/octet-stream' });
  fs.createReadStream(resolved).pipe(res);
});
server.listen(port, '0.0.0.0', () => console.log(`Pulse is listening on port ${port}`));
process.on('SIGTERM', () => server.close(() => process.exit(0)));
