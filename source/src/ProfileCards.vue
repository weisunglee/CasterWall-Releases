<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import ProfileCard from './ProfileCard.vue'
import type { ProfileRoom } from './chatParts'
import { useChatPreferences } from './chatPreferences'

const { preferences, fontClass, fontFamily } = useChatPreferences()
const cards = ref<Array<{ id: string; login: string; user: string; author: string; authorLogin: string; room: ProfileRoom; layer: number; offset: number; anchor: {x:number; y:number} }>>([])
defineProps<{ openWhisper: (login: string, recipient: string) => boolean; whisperBlocked: boolean }>()
function close(id: string) {
  cards.value = cards.value.filter(card => card.id !== id)
}
const windows = new Map<string, InstanceType<typeof ProfileCard>>()
let layer = 0
function open(login: string, user: string, author: string, authorLogin: string, room: ProfileRoom, anchor: {x:number; y:number}) {
  const key = login + '/' + user
  const existing = cards.value.find(card => card.id === key)
  if (existing) existing.layer = ++layer
  else cards.value.push({ id: key, login, user, author, authorLogin, room, anchor, layer: ++layer, offset: (cards.value.length % 7) * 24 })
  nextTick(() => windows.get(key)?.focus())
}
const sequences = new Map<string, number>()
function receive(event: Event) {
  const { login, room, sequence: next } = (event as CustomEvent<{ login: string; room: ProfileRoom; sequence: number }>).detail
  if (next <= (sequences.get(login) ?? 0)) return
  sequences.set(login, next)
  if (['permission', 'signedout', 'evicted'].includes(room.phase)) cards.value = cards.value.filter(card => card.login !== login)
  else for (const card of cards.value) if (card.login === login) card.room = room
}
function clear() { cards.value = []; sequences.clear() }
onMounted(() => {
  window.addEventListener('cw-live-chat', receive)
  window.addEventListener('cw-chat-logout', clear)
})
onBeforeUnmount(() => {
  window.removeEventListener('cw-live-chat', receive)
  window.removeEventListener('cw-chat-logout', clear)
})
defineExpose({ open })
</script>

<template>
  <ProfileCard v-for="card in cards" :key="card.id" :ref="el => el ? windows.set(card.id, el as InstanceType<typeof ProfileCard>) : windows.delete(card.id)"
    v-bind="card" :preferences="preferences" :font-class="fontClass" :font-family="fontFamily"
    :open-whisper="openWhisper" :whisper-blocked="whisperBlocked" @raise="card.layer = ++layer" @close="close(card.id)" />
</template>
