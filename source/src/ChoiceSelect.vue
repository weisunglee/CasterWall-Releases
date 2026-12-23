<script setup lang="ts">
import { computed, watch } from 'vue'
import { Check } from 'pulsoicon-vue/icons/check'
import { t } from './i18n'
import { useChoiceMenu } from './useChoiceMenu'

defineOptions({ inheritAttrs:false })
const props = defineProps<{
  label:string
  disabled?:boolean
  duplicate?:boolean
  showTitle?:boolean
  options:{ value:string; label:string; lang?:string; avatar?:string; disabled?:boolean }[]
  value:string
}>()
const emit = defineEmits<{ choose:[value:string] }>()
const current = computed(() => props.options.findIndex(item => item.value === props.value))
const duplicateLabel = computed(() => props.duplicate ? t('Channel is used in another rule') : undefined)
const title = computed(() => props.showTitle
  ? [props.options[current.value]?.label, duplicateLabel.value].filter(Boolean).join(' · ')
  : undefined)
const { id, trigger, list, open, active, close, show, choose, keydown } = useChoiceMenu({
  disabled: () => props.disabled,
  selected: () => current.value,
  count: () => props.options.length,
  choose: i => {
    const item = props.options[i]
    if (!props.disabled && item && !item.disabled && i !== current.value) emit('choose', item.value)
  },
  preferBelow: true,
})
watch(() => props.disabled, close)
watch(() => props.options.map(option => option.value).join('\n'), close)
watch(open, (visible, _, cleanup) => {
  if (!visible) return
  function outside(event: PointerEvent) {
    const target = event.target
    if (target instanceof Node && !trigger.value?.contains(target) && !list.value?.contains(target)) close()
  }
  window.addEventListener('pointerdown', outside, true)
  window.addEventListener('blur', close)
  cleanup(() => {
    window.removeEventListener('pointerdown', outside, true)
    window.removeEventListener('blur', close)
  })
})
</script>

<template>
  <button v-bind="$attrs" ref="trigger" class="quality-trigger choice-trigger" type="button" role="combobox"
    :aria-label="label" :aria-description="duplicateLabel" :aria-invalid="duplicate || undefined" :title="title" :disabled="disabled" :aria-expanded="open"
    :aria-controls="open ? id : undefined" :aria-activedescendant="open ? id + '-' + active : undefined"
    @click="open ? close() : show()" @keydown="keydown" @blur="close">
    <img v-if="options[current]?.avatar" :src="options[current].avatar" alt="">
    <span v-if="duplicate" class="duplicate-mark" aria-hidden="true">!</span>
    <span :lang="options[current]?.lang">{{ options[current]?.label }}</span>
  </button>
  <Teleport to="body">
    <div v-if="open" :id="id" ref="list" class="quality-list choice-list" role="listbox"
      :aria-label="label" @mousedown.prevent>
      <div v-for="(item, i) in options" :id="id + '-' + i" :key="item.value" role="option"
        :aria-selected="i === current" :aria-disabled="item.disabled || undefined" :class="{ active: active === i }" :lang="item.lang"
        @mousemove="active = i" @click="!item.disabled && choose(i)">
        <img v-if="item.avatar" :src="item.avatar" alt="">
        {{ item.label }}<Check v-if="i === current" :size="15" aria-hidden="true"/>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
img { width:20px; height:20px; flex:none; border-radius:50%; }
.preferences .options .choice-trigger { display:flex; align-items:center; gap:8px; margin-left:auto; max-width:100%; min-width:0; color:inherit; }
.choice-list { z-index:30; width:max-content; min-width:min(144px,95vw); max-width:100%; }
.choice-list [role=option] { display:flex; align-items:center; justify-content:space-between; gap:8px; max-width:320px; }
.choice-list svg { flex:none; }
.choice-list [aria-disabled=true] { color:var(--muted); cursor:default; }
.duplicate-mark { flex:none; font-weight:bold; }
</style>
