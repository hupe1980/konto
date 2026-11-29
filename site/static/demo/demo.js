// The live bill is the Kundenportal's demo page in a frame, so the portal's styles never
// touch this page. The frame says how tall it is; only that message, from that frame, with
// a number, resizes it.
const frame = document.querySelector('.demo-bill');

window.addEventListener('message', (event) => {
  if (!frame || event.source !== frame.contentWindow) return;
  const { konto, height } = event.data ?? {};
  if (konto !== 'height' || !Number.isFinite(height) || height <= 0) return;
  frame.style.height = `${Math.ceil(Math.min(height, 20000))}px`;
});
