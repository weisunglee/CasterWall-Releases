<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import ContextMenu from './ContextMenu.vue'
import ProfileCards from './ProfileCards.vue'
import WallView, { type WallHost } from './WallView.vue'
import { useChannelNames } from './channelNames'
import { useGuestViewers } from './useGuest'

declare global { interface Window {
  casterWallNotice?: (text: string, status: string) => void
  casterWallSession?: { guest: boolean; owner: string | null }
} }

const { names, avatars, channelAvatar, channelTitle } = useChannelNames()
const wall = ref<InstanceType<typeof WallView>>()
const profileCards = ref<InstanceType<typeof ProfileCards>>()
const viewers = useGuestViewers(computed(() => wall.value?.guest ?? false), computed(() => wall.value?.identityLogins ?? []))
watch(viewers, rows => {
  names.value = new Map([...rows].map(([login, row]) => [login, row.name]))
  avatars.value = new Map([...rows].map(([login, row]) => [login, row.avatar]))
})
const host: WallHost = {
  notices: {
    notify: (text, options) => window.casterWallNotice?.(text, options?.status ?? ''),
    remove: status => window.casterWallNotice?.('', status),
  },
  names: {
    title: channelTitle,
    avatar: channelAvatar,
    known: login => viewers.value.get(login),
  },
}
function session() {
  const state = window.casterWallSession
  if (state) wall.value?.session(state.guest, state.owner)
}
onMounted(() => {
  window.addEventListener('cw-wall-session', session)
  session()
})
onBeforeUnmount(() => window.removeEventListener('cw-wall-session', session))
</script>

<template>
  <ContextMenu/>
  <main>
    <WallView ref="wall" :host="host" @profile="(...args) => profileCards?.open(...args)"/>
  </main>
  <ProfileCards v-if="!wall?.guest" :key="wall?.chatLogin ?? ''" ref="profileCards" :open-whisper="(login, recipient) => wall?.openWhisper(login, recipient) ?? false" :whisper-blocked="wall?.whisperBlocked ?? false" />
</template>
