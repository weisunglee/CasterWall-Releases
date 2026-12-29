<script setup lang="ts">
import { computed, useId } from 'vue'
import { RotateCcw } from 'pulsoicon-vue/icons/rotate-ccw'
import { t } from './i18n'

const props = defineProps<{ label: string; caption: string; percent: number; ready: boolean; failed: boolean; compact?: boolean }>()
const emit = defineEmits<{ change: [number]; retry: [] }>()
const slider = useId()
const resetDisabled = computed(() => props.ready ? props.percent === 0 && !props.failed : !props.failed)

function reset() {
  if (resetDisabled.value) return
  if (props.ready) emit('change', 0)
  else emit('retry')
}
</script>

<template>
  <div class="window-opacity-row" :class="{ compact }">
    <label :for="slider">{{ caption }}</label>
    <input :id="slider" type="range" min="0" max="80" step="1" :value="percent" :disabled="!ready"
      :aria-label="label" :aria-valuetext="percent === 0 ? t('Opaque') : t('{a}% transparency', {a: percent})" @input="emit('change', ($event.currentTarget as HTMLInputElement).valueAsNumber)">
    <output :for="slider" aria-hidden="true">{{ percent }}%</output>
    <button type="button" :title="t('Reset transparency')" :aria-label="t('Reset transparency')"
      :aria-disabled="resetDisabled" :tabindex="resetDisabled ? -1 : 0" @click="reset">
      <RotateCcw :size="16" aria-hidden="true"/>
    </button>
    <span v-if="failed" role="status">{{ t('Could not update window transparency. Try again.') }}</span>
  </div>
</template>

<style>
.window-opacity-row {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) 4ch auto;
  gap: 6px 10px;
  align-items: center;
  padding: 6px 10px;
  font-size: 13px;
}
.window-opacity-row input { width: 100%; min-width: 0; margin: 0; accent-color: var(--accent); }
.window-opacity-row output { text-align: right; font-variant-numeric: tabular-nums; color: var(--muted); }
.window-opacity-row button { padding: 0; width: 28px; height: 28px; display: grid; place-items: center; }
.window-opacity-row button[aria-disabled=true] { opacity: .45; cursor: default; }
.window-opacity-row span { grid-column: 1 / -1; color: var(--muted); }
.window-opacity-row:not(.compact) { background: var(--surface); border: 1px solid var(--settings-group-border); border-radius: 9px; margin-top: 6px; }
.window-opacity-row.compact { border-bottom: 1px solid var(--border); flex: none; }
@media (max-width: 475px) {
  .window-opacity-row:not(.compact) { grid-template-columns: minmax(0, 1fr) 4ch auto; }
  .window-opacity-row:not(.compact) input { grid-column: 1 / -1; grid-row: 2; }
}
</style>
