<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { Check } from 'pulsoicon-vue/icons/check'
import { X } from 'pulsoicon-vue/icons/x'
import type { Notice } from './notifications'
import { t } from './i18n'

const props = defineProps<{ item: Notice; feedback?:boolean }>()
const emit = defineEmits<{ close: []; select: [] }>()
const card = ref<HTMLElement>()
let remaining = props.feedback ? 1400 : 2600
let started = 0
let timer: number | undefined
function pause() {
  if (timer === undefined) return
  clearTimeout(timer)
  timer = undefined
  remaining -= performance.now() - started
}
function resume() {
  if (!card.value || timer !== undefined || (!props.feedback && card.value.matches(':hover, :focus-within'))) return
  started = performance.now()
  timer = window.setTimeout(() => emit('close'), remaining)
}
function blur() { queueMicrotask(resume) }
onMounted(resume)
onBeforeUnmount(pause)
</script>

<template>
  <div ref="card" class="wall-toast" :class="{feedback}" role="status" :data-notice-id="item.id" @mouseenter="pause" @mouseleave="resume"
    @focusin="pause" @focusout="blur" @keydown.esc.prevent.stop="emit('close')">
    <button v-if="item.channel" class="live-toast" @click="emit('select')">
      <img v-if="item.channel?.avatar" :src="item.channel.avatar" alt="" width="32" height="32">
      <span>{{ item.text }}<small>{{ t('Click to add to the stream wall') }}</small></span>
    </button>
    <template v-else><Check v-if="feedback" :size="16" aria-hidden="true"/><span>{{ item.text }}</span></template>
    <b v-if="item.count > 1">×{{ item.count }}</b>
    <button v-if="!feedback" :aria-label="t('Close')" @click="emit('close')"><X :size="16"/></button>
  </div>
</template>

<style scoped>
.wall-toast { position:absolute; bottom:min(46px,30%); left:50%; transform:translateX(-50%); z-index:7; display:flex; gap:8px; align-items:center; width:max-content; max-width:calc(100% - 16px); max-height:calc(70% - 6px); overflow:auto; padding:7px 8px 7px 14px; background:var(--toast-surface); color:var(--notification-text); border:1px solid var(--toast-border); border-radius:10px; font-size:14px; line-height:1.45; box-shadow:0 3px 12px var(--shadow-strong); }
.feedback { bottom:auto; top:8px; pointer-events:none; padding:7px 12px; }
.feedback svg { flex:none; color:var(--accent); }
span { min-width:0; overflow-wrap:anywhere; }
button { display:flex; gap:8px; align-items:center; padding:4px; min-width:0; background:transparent; border:0; color:inherit; font:inherit; text-align:left; }
button:last-child { flex:none; color:var(--muted); }
button:hover,b { color:var(--accent); }
img { border-radius:50%; }
small { display:block; color:var(--muted); }
</style>
