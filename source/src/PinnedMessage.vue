<script setup lang="ts">
import { t } from './i18n'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { Pin } from 'pulsoicon-vue/icons/pin'
import { PinOff } from 'pulsoicon-vue/icons/pin-off'
import { Pencil } from 'pulsoicon-vue/icons/pencil'
import { Clock } from 'pulsoicon-vue/icons/clock'
import { ChevronUp } from 'pulsoicon-vue/icons/chevron-up'
import { ChevronLeft } from 'pulsoicon-vue/icons/chevron-left'
import { ChevronRight } from 'pulsoicon-vue/icons/chevron-right'

export interface Pinned {
  id: string
  user: string
  author: string
  text: string | null
  updated: string
  ends: number | null
  editable: boolean
}

const props = defineProps<{ pins: Pinned[]; busy: boolean }>()
const emit = defineEmits<{ change: [pin: Pinned, seconds: number | null] }>()
const expanded = ref(true)
const editing = ref(false)
const minutes = ref<number | string>(15)
const now = ref(Date.now())
const timer = setInterval(() => { now.value = Date.now() }, 500)
onBeforeUnmount(() => clearInterval(timer))
const selected = ref('')
const active = computed(() => props.pins.filter(item => item.ends === null || item.ends > now.value))
const index = computed(() => Math.max(0, active.value.findIndex(item => item.id === selected.value)))
const pin = computed(() => active.value[index.value])
watch(pin, item => { selected.value = item?.id ?? '' }, { immediate: true })
watch(() => [pin.value?.id, pin.value?.updated, pin.value?.editable].join('/'), () => {
  editing.value = false
  minutes.value = 15
})
function move(step: number) {
  const count = active.value.length
  if (count > 1) selected.value = active.value[(index.value + step + count) % count].id
}
let lastWheel = -Infinity
function wheel(event: WheelEvent) {
  const target = event.target as HTMLElement
  const bar = event.currentTarget as HTMLElement
  if (event.ctrlKey || active.value.length < 2 || target.closest('input')) return
  if (bar.scrollHeight > bar.clientHeight && !target.closest('.pin-header')) return
  const delta = Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY
  if (!delta) return
  event.preventDefault()
  const elapsed = event.timeStamp - lastWheel
  lastWheel = event.timeStamp
  if (elapsed > 160) move(Math.sign(delta))
}
const remaining = computed(() => {
  if (!pin.value) return ''
  if (pin.value.ends === null) return t('Until stream ends')
  const seconds = Math.ceil((pin.value.ends - now.value) / 1000)
  if (seconds <= 0) return ''
  return t('{a} left', { a: [Math.floor(seconds / 60), seconds % 60].map(n => String(n).padStart(2, '0')).join(':') })
})
const custom = computed(() => {
  const seconds = Number(minutes.value) * 60
  return Number.isInteger(seconds) && seconds >= 30 && seconds <= 1800 ? seconds : 0
})
function change(seconds: number | null) {
  if (!pin.value.editable || props.busy || (pin.value.ends !== null && pin.value.ends <= Date.now())) return
  emit('change', pin.value, seconds)
}
</script>

<template>
  <section v-if="pin && remaining" class="pinned-message" @wheel="wheel" :aria-label="t('Pinned message')">
    <div class="pin-header" @keydown.left.prevent="move(-1)" @keydown.right.prevent="move(1)">
      <button type="button" class="pin-heading" :aria-expanded="expanded" @click="expanded = !expanded">
        <Pin :size="17" />{{ t('Pinned message') }}
        <span><Clock :size="14" />{{ remaining }}</span>
        <ChevronUp :size="15" :class="{ collapsed: !expanded }" />
      </button>
      <div v-if="active.length > 1" class="pin-nav">
        <button type="button" :aria-label="t('Previous pinned message')" :title="t('Previous pinned message')" @click="move(-1)"><ChevronLeft :size="16" /></button>
        <span aria-live="polite">{{ index + 1 }}/{{ active.length }}</span>
        <button type="button" :aria-label="t('Next pinned message')" :title="t('Next pinned message')" @click="move(1)"><ChevronRight :size="16" /></button>
      </div>
    </div>
    <div v-if="expanded" :key="[pin.id, pin.updated, pin.editable].join('/')" class="pin-detail">
      <div><strong>{{ pin.author }}</strong>：{{ pin.text ?? t('Message content unavailable') }}</div>
      <template v-if="pin.editable">
        <div class="pin-actions">
          <button :disabled="busy" :aria-expanded="editing" @click="editing = !editing"><Pencil :size="15" />{{ t('Change duration') }}</button>
          <button :disabled="busy" @click="change(null)"><PinOff :size="15" />{{ t('Unpin') }}</button>
        </div>
        <template v-if="editing">
          <div class="pin-actions">
            <button v-for="n in [1,5,10,30]" :key="n" :disabled="busy" @click="change(n * 60)">{{ t('{a} min', { a: n }) }}</button>
            <button :disabled="busy" @click="change(0)">{{ t('Until stream ends') }}</button>
          </div>
          <form class="pin-actions" @submit.prevent="custom && change(custom)">
            <label><input v-model.number="minutes" :disabled="busy" type="number" min="0.5" max="30" step="any" required :aria-label="t('Custom pin minutes')" /> {{ t('minutes') }}</label>
            <button class="apply" :disabled="busy || !custom">{{ t('Apply') }}</button>
          </form>
        </template>
      </template>
    </div>
  </section>
</template>

<style scoped>
.pinned-message {
  flex: 0 1 auto;
  min-height: 32px;
  max-height: 55%;
  overflow: auto;
  overflow-wrap: anywhere;
  font-size: 13px;
  color: var(--pin-text);
  background: var(--pin-surface);
  border: 1px solid var(--pin-border);
  border-inline-start: 4px solid var(--pin-accent);
  border-radius: 7px;
}
.pin-heading, .pin-actions, .pin-actions button, .pin-heading span {
  display: flex;
  align-items: center;
  gap: 5px;
}
.pin-header {
  display: flex;
  position: sticky;
  top: 0;
  background: var(--pin-hover-surface);
}
.pin-nav {
  display: flex;
  align-items: center;
  color: var(--pin-icon);
  font-size: 12px;
  font-weight: max(600, var(--ui-weight,400));
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}
.pin-nav button {
  display: grid;
  place-items: center;
  padding: 0 4px;
  min-height: 28px;
  border: 0;
  background: transparent;
  color: inherit;
}
.pin-heading {
  flex: 1;
  min-width: 0;
  flex-wrap: wrap;
  color: var(--pin-icon);
  font-weight: max(650, var(--ui-weight,400));
  background: var(--pin-hover-surface);
  border: none;
  padding: 7px 9px;
  border-radius: 0;
}
.pin-heading span { margin-inline-start: auto; font-size: 12px; font-variant-numeric: tabular-nums; color: var(--pin-time-text); }
.collapsed { transform: rotate(180deg); }
.pin-detail { padding: 6px 9px 9px; white-space: pre-wrap; }
strong { color: var(--pin-success); }
.pin-actions { flex-wrap: wrap; margin-top: 7px; }
.pin-actions button, input { padding: 4px 5px; border-color: var(--pin-input-border); background: var(--pin-input-surface); }
.pin-nav button:hover, .pin-actions button:hover, .pin-heading:hover { background: var(--pin-control-hover); }
.pin-actions button:is(.apply, [aria-expanded=true]) { background: var(--pin-accent); color: var(--pin-accent-text); }
input { width: 72px; }
</style>
