<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, useId } from 'vue'
import { ColorPicker } from 'pulsoicon-vue'
import { closeColorPanel, openColorPanel } from './colorPanel'
import { enterColor, flushColors } from './colorSave'
import type { ColorKey } from './themes'
import { t } from './i18n'

const props = defineProps<{ label:string; colorKey:ColorKey|'message'|'nickname'; disabled?:boolean; modelValue:string }>()
const emit = defineEmits<{ 'update:modelValue':[value:string] }>()
const id = useId()
const input = ref<HTMLInputElement>()
const mac = navigator.platform.startsWith('Mac')
const picker = navigator.platform.startsWith('Win') && window.isSecureContext
  ? (window as Window & {EyeDropper?:new () => {open():Promise<{sRGBHex:string}>}}).EyeDropper
  : undefined
const canPick = mac ? typeof window.casterColorPanel === 'function' : !!picker
const title = computed(() => mac
  ? t('Open the color panel for {a}',{a:props.label})
  : t('Pick a screen color for {a}',{a:props.label}))

function update(field:HTMLInputElement) {
  enterColor(props.colorKey)
  emit('update:modelValue',field.value)
  nextTick(() => {
    if (field.value !== props.modelValue) field.value = props.modelValue
  })
}

async function pick() {
  const field = input.value
  if (!field || field.matches(':disabled')) return
  if (mac) {
    openColorPanel(field)
    return
  }
  if (!picker) return
  try {
    const {sRGBHex} = await new picker().open()
    if (!field.isConnected || field.matches(':disabled') || !/^#[0-9a-f]{6}$/i.test(sRGBHex) || sRGBHex.toLowerCase() === field.value) return
    field.value = sRGBHex
    update(field)
    flushColors()
  } catch {
    return
  }
}
function swatch(event:MouseEvent) {
  if (!mac || !canPick) return
  event.preventDefault()
  pick()
}

onBeforeUnmount(() => {
  closeColorPanel(input.value)
  flushColors()
})
</script>

<template>
  <div class="color-field">
    <label :for="id">{{ label }}</label>
    <slot/>
    <span class="color-controls" @focusin="enterColor(colorKey)" @click.capture="enterColor(colorKey)">
      <button v-if="canPick" class="eyedropper" type="button" :title="title" :aria-label="title" :disabled="disabled" @click="pick">
        <ColorPicker :size="16" aria-hidden="true"/>
      </button>
      <input ref="input" :id="id" type="color" :data-color="colorKey" :value="modelValue" :disabled="disabled"
        @click="swatch" @input="update($event.target as HTMLInputElement)" @change="!mac && flushColors()">
    </span>
  </div>
</template>

<style scoped>
.color-controls { margin-left:auto; display:flex; align-items:center; gap:4px; flex:none; }
.preferences .appearance .color-field label { min-height:0; padding:0; font:inherit; overflow-wrap:anywhere; }
.preferences .options .eyedropper { display:grid; place-items:center; width:28px; height:28px; border:0; padding:0; background:transparent; color:var(--muted); }
.preferences .options .eyedropper:enabled:hover { color:var(--accent); background:var(--control-hover); }
</style>
