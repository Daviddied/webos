import { defineConfig } from 'vite';

/**
 * CSP de production — contrat §5.3 + minimum additif vérifié (probe Chromium 159,
 * commentaire t_793e468b #202) :
 *   - `script-src 'self' 'wasm-unsafe-eval'` : SANS ce mot-clé, CSP3 bloque la
 *     compilation WebAssembly → le noyau ABI v1 ne peut pas démarrer.
 *     `'wasm-unsafe-eval'` n'autorise QUE la compilation WASM (pas l'eval JS).
 *   - Le reste est exactement la CSP contractuelle.
 * En dev, Vite injecte du CSS via <style> (bloqué par default-src 'self') :
 * on sert une CSP de dev assouplie sur styles uniquement, documentée.
 */
const CSP_PROD =
  "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https:; img-src 'self' data:; object-src 'none'; base-uri 'none'";
const CSP_DEV =
  "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self' https:; img-src 'self' data:; object-src 'none'; base-uri 'none'";

export default defineConfig(({ command }) => ({
  base: './',
  plugins: [
    {
      name: 'webos-csp-meta',
      transformIndexHtml(html: string) {
        if (command !== 'build') return html;
        return html.replace(
          '</title>',
          `</title>\n    <meta http-equiv="Content-Security-Policy" content="${CSP_PROD}">`
        );
      },
    },
  ],
  server: { headers: { 'Content-Security-Policy': CSP_DEV } },
  preview: { headers: { 'Content-Security-Policy': CSP_PROD } },
  build: {
    target: 'es2022',
    outDir: 'dist',
    assetsInlineLimit: 0,
    sourcemap: false,
    chunkSizeWarningLimit: 600,
  },
  test: {
    environment: 'node',
    include: ['tests/**/*.test.ts'],
  },
}));