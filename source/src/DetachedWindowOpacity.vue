<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, useTemplateRef } from 'vue'
import { t } from './i18n'
import { useWindowOpacity } from './useWindowOpacity'
import WindowOpacitySlider from './WindowOpacitySlider.vue'

defineProps<{ channel: string }>()

const { available, percent, ready, failed, request } = useWindowOpacity()
const open = ref(false)
const button = useTemplateRef<HTMLButtonElement>('opacityButton')

function focusToggle() {
  button.value?.focus()
}

onMounted(() => window.addEventListener('cw-detached-mounted', focusToggle))
onBeforeUnmount(() => window.removeEventListener('cw-detached-mounted', focusToggle))

async function collapse() {
  open.value = false
  await nextTick()
  focusToggle()
}
</script>

<template>
  <div class="chat-heading">
    <slot/>
    <button v-if="available" ref="opacityButton" type="button" class="window-opacity-toggle"
      :title="t('{a} window transparency', {a: channel})" :aria-label="t('{a} window transparency', {a: channel})"
      :aria-expanded="open" aria-controls="detached-opacity" @click="open = !open"
      @keydown.escape.stop="open && collapse()">
      <svg width="18" height="18" viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <circle cx="12" cy="12" r="8.8" stroke="currentColor" stroke-width="1.6"/>
        <path d="M12 3.2a8.8 8.8 0 0 0 0 17.6Z" fill="currentColor"/>
      </svg>
    </button>
    <slot name="pin"/>
  </div>
  <div v-if="available" v-show="open" id="detached-opacity" @keydown.escape.stop.prevent="collapse">
    <WindowOpacitySlider compact :label="t('{a} window transparency', {a: channel})" :caption="t('Transparency')" :percent="percent" :ready="ready" :failed="failed"
      @change="request" @retry="request(null)"/>
  </div>
</template>

<style>
.chat-heading .window-opacity-toggle {
  margin-left: auto;
  display: grid;
  place-items: center;
  width: 32px;
  height: 32px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
}
.chat-heading .window-opacity-toggle:hover { background: var(--window-pin-hover); }
.chat-heading .window-opacity-toggle[aria-expanded=true] {
  color: var(--accent);
  background: var(--utility-active-surface);
  border-color: var(--window-pin-border);
}
</style>
