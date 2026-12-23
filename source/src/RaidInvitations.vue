<script setup lang="ts">
import { onMounted, onUnmounted, ref, watch } from 'vue'
import { t } from './i18n'
import type { Invitation, Raid } from './useRaids'

const props = defineProps<{
  invitations: Invitation[]
  enlarged: boolean
  docked: boolean
  raidText: (raid: Raid) => string
}>()
defineEmits<{ dismiss: [item: Invitation, follow?: boolean] }>()

const now = ref(Date.now())
let countdown: ReturnType<typeof setInterval> | undefined
function updateTime() {
  now.value = Date.now()
}
watch(() => props.invitations.at(-1), updateTime)
onMounted(() => { countdown = setInterval(updateTime, 250) })
onUnmounted(() => clearInterval(countdown))
</script>

<template>
  <div class="raid-invitations" :class="{enlarged, docked}">
    <div v-for="item in invitations" :key="item.raid.id">
      <span role="alert">{{ t('{a}. Follow the raid?', {a:raidText(item.raid)}) }}</span>
      <time>{{ t('{a} s', {a:Math.max(0,Math.ceil((item.expires-now)/1000))}) }}</time>
      <button @click="$emit('dismiss',item,true)">{{ t('Follow') }}</button>
      <button @click="$emit('dismiss',item)">{{ t('Skip') }}</button>
    </div>
  </div>
</template>
