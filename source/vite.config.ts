import { defineConfig } from 'vite'
import manifest from './package.json' with { type: 'json' }
import vue from '@vitejs/plugin-vue'

export default defineConfig({
  define: { __APP_VERSION__: JSON.stringify(manifest.version) },
  plugins: [vue()],
  css: {
    postcss: {
      plugins: [{
        postcssPlugin: 'casterwall-ui-size',
        Declaration: {
          'font-size'(decl) {
            if (/^[\d.]+px$/.test(decl.value)) decl.value = `calc(${decl.value} * var(--ui-scale, 1))`
          },
        },
      }],
    },
  },
  build: {
    rolldownOptions: {
      output: { entryFileNames: 'wall.js', assetFileNames: '[name][extname]' },
    },
  },
  clearScreen: false,
  server: {
    host: 'localhost',
    port: 1420,
    strictPort: true,
    hmr: { host: 'localhost', clientPort: 1420 },
    headers: {
      'Content-Security-Policy': "default-src 'self'; frame-src https://player.twitch.tv; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
      'Referrer-Policy': 'strict-origin-when-cross-origin',
    },
  },
})
