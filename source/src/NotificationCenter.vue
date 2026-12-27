<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, shallowRef } from 'vue'
import { Bell } from 'pulsoicon-vue/icons/bell'
import { X } from 'pulsoicon-vue/icons/x'
import { t } from './i18n'
import type { GrabNotice, Notice } from './notifications'

const props = defineProps<{ history: Notice[]; unread: boolean; grab: GrabNotice }>()
const emit = defineEmits<{ clear: []; read: []; open: []; select: [item: Notice] }>()
const bell = ref<HTMLButtonElement>()
const panel = ref<HTMLElement>()
const opened = ref(false)
const dragging = ref(false)
const pressedHistory = shallowRef<Notice[]>()

function grabChannel(event: PointerEvent, item: Notice) {
  if (!item.channel) return
  const source = event.currentTarget as HTMLElement
  if (!props.grab(event, item, {
    start: () => { dragging.value = true },
    touchPanY: true,
    finish(placed, dragged) {
      if (placed) close()
      dragging.value = false
      pressedHistory.value = undefined
      if (dragged && !placed) void nextTick(() => {
        if (opened.value) (source.isConnected ? source : panel.value)?.focus({preventScroll:true})
      })
    },
  })) return
  pressedHistory.value = props.history
}

const clock = new Intl.DateTimeFormat(undefined, {hour:'2-digit',minute:'2-digit',hourCycle:'h23'})

function close(restore = true) {
  opened.value = false
  if (restore) bell.value?.focus({preventScroll:true})
}
defineExpose({ close })
function toggle() {
  if (opened.value) return close()
  opened.value = true
  emit('open')
  nextTick(() => panel.value?.focus())
}
function select(item: Notice) {
  if (item.channel || item.status === 'update') close()
  emit('select', item)
}
function outside(event: Event) {
  if (!opened.value || pressedHistory.value || !(event.target instanceof Node)) return
  if (!bell.value?.contains(event.target) && !panel.value?.contains(event.target)) close(false)
}
function escape(event: KeyboardEvent) {
  if (!opened.value || pressedHistory.value || event.key !== 'Escape') return
  event.preventDefault()
  event.stopPropagation()
  close()
}
onMounted(() => {
  document.addEventListener('pointerdown', outside, true)
  document.addEventListener('focusin', outside, true)
  window.addEventListener('keydown', escape, true)
})
onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', outside, true)
  document.removeEventListener('focusin', outside, true)
  window.removeEventListener('keydown', escape, true)
})
</script>

<template>
  <button ref="bell" type="button" class="notification-bell" aria-controls="notifications" :aria-expanded="opened && !dragging"
    :aria-label="unread ? t('App notifications, unread') : t('App notifications')" :title="t('App notifications')" @click="toggle">
    <Bell :size="18" aria-hidden="true"/><i v-if="unread"/>
  </button>
  <Teleport defer to=".wall-row">
    <section v-if="opened" id="notifications" ref="panel" :class="{ dragging }" tabindex="-1" :aria-label="t('App notifications')">
      <div class="actions">
        <strong>{{ t('App notifications') }}</strong>
        <button :aria-label="t('Close')" @click="close()"><X :size="16"/></button>
      </div>
      <div class="actions">
        <button :disabled="!unread" @click="emit('read'); panel?.focus()">{{ t('Mark all as read') }}</button>
        <button :disabled="!history.length" @click="emit('clear'); panel?.focus()">{{ t('Clear all') }}</button>
      </div>
      <p v-if="!(pressedHistory ?? history).length">{{ t('No notifications yet') }}</p>
      <ol v-else>
        <li v-for="item in pressedHistory ?? history" :key="item.id">
          <button :class="{ unread:item.unread, 'notice-grab':item.channel }" @pointerdown="grabChannel($event,item)" @click="select(item)">
            <span>{{ item.text }}</span>
            <small><i v-if="item.unread" :aria-label="t('Unread')" role="img"/>{{ clock.format(item.time) }}
              <b v-if="item.count > 1">×{{ item.count }}</b>
              <em v-if="item.channel">{{ t('Click to add to the stream wall') }}</em>
              <em v-if="item.status === 'update'">{{ t('Release notes') }}</em>
            </small>
          </button>
        </li>
      </ol>
    </section>
  </Teleport>
</template>

<style scoped>
.notification-bell { position:relative; flex:none; width:32px; height:32px; padding:0; display:grid; place-items:center; background:var(--background); color:var(--muted); border-color:transparent; }
.notification-bell[aria-expanded=true],.notification-bell:hover { color:var(--accent); background:var(--utility-active-surface); }
i { display:inline-block; width:7px; height:7px; border-radius:50%; background:var(--accent); }
.notification-bell i { position:absolute; right:4px; top:4px; box-shadow:0 0 0 2px var(--background); }
#notifications { position:absolute; z-index:7; top:0; right:calc(8px + var(--chat-space,0px)); width:min(360px,100% - 16px - var(--chat-space,0px)); max-height:calc(100% - 6px); overflow:auto; overscroll-behavior:contain; background:var(--sidebar); border:1px solid var(--notification-border); border-radius:12px; padding:10px; box-shadow:0 10px 30px var(--overlay); font-size:14px; }
.actions,small { display:flex; align-items:center; gap:8px; }
.actions { justify-content:space-between; }
.actions + .actions { margin:6px 0; }
.actions button { display:flex; padding:4px 7px; font-size:13px; }
ol { list-style:none; margin:0; padding:0; }
li button { display:block; width:100%; text-align:left; border:none; border-top:1px solid var(--border); border-radius:0; padding:10px 8px; background:transparent; font-size:14px; line-height:1.45; overflow-wrap:anywhere; color:var(--muted); }
li .unread { background:var(--notification-unread-surface); color:var(--notification-text); }
li button:hover { background:var(--notification-hover-surface); }
small { color:var(--muted); margin-top:4px; flex-wrap:wrap; }
em { color:var(--accent); font-style:normal; margin-left:auto; }
#notifications.dragging { visibility:hidden; }
#notifications p { padding:16px 0; text-align:center; }

@media (max-height:260px) {
  #notifications { padding:5px 8px; }
  .actions + .actions { margin:2px 0; }
  li button { padding:5px; }
}
</style>
