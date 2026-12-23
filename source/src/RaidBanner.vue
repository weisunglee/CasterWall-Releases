<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { CircleX } from 'pulsoicon-vue/icons/circle-x'
import { Clock } from 'pulsoicon-vue/icons/clock'
import { ExternalLink } from 'pulsoicon-vue/icons/external-link'
import { Rocket } from 'pulsoicon-vue/icons/rocket'
import { Users } from 'pulsoicon-vue/icons/users'
import { openChatLink } from './chatLinks'
import { t } from './i18n'

export interface WatchedRaid {
  id: string
  source: string
  target: string
  login: string
  name: string
  avatar: string
  startedAt: number
  endsAt: number
  raidNowAt: number
  viewers: number | null
  outcome: 'pending' | 'going' | 'canceled'
}

const props = defineProps<{
  raid: WatchedRaid
  login: string
  role?: 'owner' | 'moderator'
  cancelable?: boolean
  busy?: boolean
  openTwitch?: () => void
}>()
const emit = defineEmits<{ cancel: [] }>()
const now = ref(Date.now())
watch(() => props.raid.endsAt, (endsAt, _, onCleanup) => {
  now.value = Date.now()
  if (endsAt <= now.value) return
  const timer = setInterval(() => {
    now.value = Date.now()
    if (now.value >= endsAt) clearInterval(timer)
  }, 250)
  onCleanup(() => clearInterval(timer))
}, { immediate: true })
const duration = computed(() => Math.max(90, Math.ceil((props.raid.endsAt - props.raid.startedAt) / 1000)))
const remaining = computed(() => Math.max(0, Math.min(duration.value, Math.ceil((props.raid.endsAt - now.value) / 1000))))
const countdown = computed(() => [Math.floor(remaining.value / 60), remaining.value % 60].map(n => String(n).padStart(2, '0')).join(':'))
const handoff = computed(() => props.role === 'owner' ? t('Raid now on Twitch') : props.role === 'moderator' ? t('Manage the raid on Twitch') : t('Join the raid on Twitch'))
</script>

<template>
  <section v-if="remaining" class="pending-raid">
    <div>
      <CircleX v-if="raid.outcome === 'canceled'" :size="16" aria-hidden="true"/>
      <template v-else>
        <img v-if="raid.avatar" :src="raid.avatar" alt="" width="22" height="22" referrerpolicy="no-referrer"/>
        <Rocket v-else :size="16" aria-hidden="true"/>
      </template>
      <strong role="status">{{ raid.outcome === 'canceled' ? t('Raid canceled') : raid.outcome === 'going' ? t('Raid is going') : t('Raiding {a}', {a: raid.name}) }}</strong>
      <template v-if="raid.outcome === 'pending'">
        <Clock :size="15" aria-hidden="true"/><time>{{ countdown }}</time>
      </template>
    </div>
    <template v-if="raid.outcome === 'pending'">
      <progress :value="remaining" :max="duration" :aria-label="t('Time left for the raid')"/>
      <div class="pending-raid-actions">
        <span v-if="raid.viewers !== null"><Users :size="15" aria-hidden="true"/>{{ t('{n} viewers ready', {n: raid.viewers}) }}</span>
        <button v-if="cancelable" type="button" :disabled="busy" :title="t('Cancel raid')" :aria-label="t('Cancel raid')" @click="$event.isTrusted && emit('cancel')"><CircleX :size="16" aria-hidden="true"/></button>
        <button v-if="openTwitch" class="website" type="button" :disabled="role === 'owner' && raid.raidNowAt > now" :title="handoff" :aria-label="handoff" @click="$event.isTrusted && openTwitch()"><ExternalLink :size="16" aria-hidden="true"/></button>
        <button v-else type="button" :title="handoff" :aria-label="handoff" @click="openChatLink($event, login, 'https://www.twitch.tv/' + login)"><ExternalLink :size="16" aria-hidden="true"/></button>
      </div>
    </template>
  </section>
</template>
