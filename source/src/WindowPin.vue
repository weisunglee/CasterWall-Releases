<script lang="ts">
import { computed, ref } from 'vue'
import { Pin } from 'pulsoicon-vue/icons/pin'
import { t } from './i18n'

declare global {
  interface Window {
    __cwPin?: (value: boolean | null) => void
  }
}

const pinned = ref(false)
const pending = ref(false)
const failed = ref(false)
let timeout: number

function request(value: boolean | null) {
  if (pending.value || !window.__cwPin) return
  pending.value = true
  failed.value = false
  timeout = window.setTimeout(reject, 3000)
  try { window.__cwPin(value) } catch { reject() }
}

function reject() {
  clearTimeout(timeout)
  pending.value = false
  failed.value = true
}

const available = ref(false)
function connect() {
  if (available.value || !window.__cwPin) return
  available.value = true
  window.addEventListener('cw-pin', event => {
    const data = (event as CustomEvent).detail
    if (typeof data?.pinned !== 'boolean') return reject()
    clearTimeout(timeout)
    pinned.value = data.pinned
    failed.value = !!data.error
    pending.value = false
  })
  request(null)
}
window.addEventListener('cw-ready', connect)
connect()
</script>

<script setup lang="ts">
const label = computed(() => pinned.value ? t('Stop keeping this window on top') : t('Keep this window on top'))
</script>

<template>
  <button v-if="available" type="button" class="window-pin" :aria-pressed="pinned" :aria-label="label"
    :title="failed ? t('Could not update window position. Try again.') : label" :aria-busy="pending"
    :class="{failed}" @click="request(!pinned)">
    <Pin :size="18" :animated="false" aria-hidden="true"/>
  </button>
</template>

<style>
:is(.tile-heading, .chat-heading, .wall-toolbar) .window-pin {
  flex: none;
  display: grid;
  place-items: center;
  width: 32px;
  height: 32px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--muted);
  transition: background .18s, color .18s;
}
.window-pin svg { transform: rotate(40deg); transition: transform .18s; }
button.window-pin[aria-pressed=true] { color: var(--accent); background: var(--utility-active-surface); border-color: var(--window-pin-border); }
.window-pin[aria-pressed=true] svg { transform: none; fill: currentColor; }
button.window-pin:hover { background: var(--window-pin-hover); }
button.window-pin.failed { border-color: var(--window-pin-error); }
.tile-heading button.window-pin { width: 28px; height: 28px; }
@media (prefers-reduced-motion: reduce) {
  :is(.tile-heading, .chat-heading, .wall-toolbar) .window-pin, .window-pin svg { transition: none; }
}
</style>
