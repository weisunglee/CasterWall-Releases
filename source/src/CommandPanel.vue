<script setup lang="ts">
import EditAction from './EditAction.vue'
import { t } from './i18n'
import { computed, onMounted, ref } from 'vue'
import type { Fields, Options } from './chatCommands'
const props = defineProps<{ login: string; pending: { actor: string; options: Options } }>()
const emit = defineEmits<{ cancel: []; proceed: [fields?: Fields, reason?: string] }>()
const panel = ref<HTMLDialogElement>()
const title = ref('')
const choices = ref(['',''])
const seconds = ref(60)
const options = computed(() => props.pending.options)
const poll = computed(() => options.value?.kind === 'poll')
const canCreate = computed(() => title.value.trim() && choices.value.every(s => s.trim()) &&
  Number.isInteger(seconds.value) && seconds.value >= (poll.value ? 15 : 1) && seconds.value <= 1800)
function manage(status: string, winner?: string) {
  if (options.value) emit('proceed', { id: options.value.id, status, winner })
}
onMounted(() => panel.value?.showModal())
</script>

<template>
  <dialog ref="panel" class="about-dialog command-panel" @cancel.prevent="emit('cancel')" @keydown.enter.prevent.stop @keydown.esc.stop>
    <h2>{{ options?.kind === 'warn' ? t('Enter a warning reason') : poll ? t('Create poll') : t('Channel prediction') }}</h2>
    <small>{{ t('Acting as ID {a} · #{b}', { a: pending.actor, b: login }) }}</small>
    <template v-if="options?.kind === 'warn'">
      <input v-model="title" :placeholder="t('Warning reason (up to 500 characters)')" autocomplete="off">
    </template>
    <template v-else-if="options?.kind === 'manage'">
      <p>{{ options.title }} · {{ options.status === 'ACTIVE' ? t('Active') : t('Locked') }}</p>
      <button v-if="options.status === 'ACTIVE'" @click="manage('LOCKED')">{{ t('Lock prediction') }}</button>
      <template v-else>
        <button v-for="choice in options.choices" :key="choice.id" @click="manage('RESOLVED',choice.id)">{{ t('Resolve for {a}', { a: choice.title }) }}</button>
      </template>
      <button @click="manage('CANCELED')">{{ t('Cancel prediction and refund points') }}</button>
    </template>
    <template v-else>
      <label>{{ t('Title (up to {a} characters)', { a: poll ? 60 : 45 }) }}<input v-model="title" autocomplete="off"></label>
      <label v-for="(_,index) in choices" :key="index">{{ t('Option {a} (up to 25 characters)', { a: index+1 }) }}<input v-model="choices[index]" autocomplete="off"></label>
      <div>
        <button :disabled="choices.length >= (poll ? 5 : 10)" @click="choices.push('')">{{ t('Add option') }}</button>
        <button :disabled="choices.length <= 2" @click="choices.pop()">{{ t('Remove last option') }}</button>
      </div>
      <label>{{ t('Seconds ({a}–1800)', { a: poll ? 15 : 1 }) }}<input v-model.number="seconds" type="number" :min="poll ? 15 : 1" max="1800"></label>
    </template>
    <footer>
      <EditAction autofocus @click="emit('cancel')"/>
      <button v-if="options?.kind === 'warn'" :disabled="!title.trim()" @click="emit('proceed',undefined,title.trim())">{{ t('Send warning') }}</button>
      <button v-else-if="options?.kind !== 'manage'" :disabled="!canCreate" @click="emit('proceed',{title,choices,seconds})">{{ poll ? t('Create poll') : t('Create prediction') }}</button>
    </footer>
  </dialog>
</template>

<style scoped>
.command-panel[open] { display: grid; gap: 12px; width: min(26rem, 92vw); max-height: 85vh; overflow: auto; overflow-wrap: anywhere; }
.command-panel p { white-space: pre-wrap; }
.command-panel input { display: block; width: 100%; margin-top: 4px; }
.command-panel footer { display: flex; justify-content: flex-end; gap: 8px; }
.command-panel::backdrop { background: var(--backdrop-strong); }
</style>
