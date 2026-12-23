<script setup lang="ts">
import EditAction from './EditAction.vue'
import { t } from './i18n'
import { computed, onMounted, ref } from 'vue'
import { Pin } from 'pulsoicon-vue/icons/pin'
import type { Line } from './ChatLine.vue'

defineProps<{ login:string; line:Line }>()
const emit = defineEmits<{ submit:[seconds:number]; close:[] }>()
const dialog = ref<HTMLDialogElement>()
const duration = ref<number | string>(300)
const untilEnd = ref(false)
const valid = computed(() => untilEnd.value || (typeof duration.value === 'number' && Number.isInteger(duration.value) && duration.value >= 30 && duration.value <= 1800))
onMounted(() => dialog.value?.showModal())
</script>

<template>
  <dialog ref="dialog" :aria-label="t('Pinned message')" @keydown.esc.stop @close="emit('close')">
    <form @submit.prevent="valid && emit('submit',untilEnd ? 0 : Number(duration))">
      <h3><Pin :size="18" />{{ t('Pinned message · #{a}', { a: login }) }}</h3>
      <div><strong>{{ line.author }}</strong>：{{ line.text }}</div>
      <label>{{ t('Pin duration in seconds') }}<input v-model.number="duration" type="number" min="30" max="1800" required :disabled="untilEnd"></label>
      <small>{{ t('30 to 1800 seconds') }}</small>
      <label><input v-model="untilEnd" type="checkbox">{{ t('Until stream ends') }}</label>
      <footer>
        <EditAction @click="dialog?.close()"/>
        <EditAction save :label="t('Pin')" :disabled="!valid"/>
      </footer>
    </form>
  </dialog>
</template>

<style scoped>
dialog { width:min(340px,calc(100% - 24px)); color:inherit; background:var(--surface); border:1px solid var(--border); border-radius:12px; overflow-wrap:anywhere; }
dialog::backdrop { background:var(--overlay); }
form { display:grid; gap:10px; }
h3,label,footer { display:flex; align-items:center; gap:8px; margin:0; }
div { padding:10px; background:var(--background); max-height:26vh; overflow:auto; border-radius:6px; }
input[type=number] { flex:1; min-width:0; width:6em; }
small { color:var(--muted); }
footer { justify-content:end; }
</style>
