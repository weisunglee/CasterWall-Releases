<script setup lang="ts">
import { useSaved } from './useSaved'
import { Check } from 'pulsoicon-vue/icons/check'
import EditAction from './EditAction.vue'
import { t } from './i18n'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { offer } from './contextMenu'
import { Users } from 'pulsoicon-vue/icons/users'
import { Plus } from 'pulsoicon-vue/icons/plus'
import { ChevronRight } from 'pulsoicon-vue/icons/chevron-right'
import { Pencil } from 'pulsoicon-vue/icons/pencil'
import { Trash } from 'pulsoicon-vue/icons/trash'
import { X } from 'pulsoicon-vue/icons/x'
import { dropInto, type ChannelGroup, type DragItem, type GroupTarget, type Member } from './channelGroups'
import type { Channel } from './channels'

declare global {
  interface Window { casterChannelGroups?: (owner:string, groups:ChannelGroup[] | null) => void }
}
const { saved, showSaved } = useSaved()
const props = defineProps<{owner:string; grabbing:boolean; live:Channel[]; offline:Channel[]; target?:GroupTarget; drag?:DragItem | null}>()
const emit = defineEmits<{grab:[event:PointerEvent, item:DragItem]; choose:[login:string]; add:[item:DragItem]; notify:[message:string]}>()
const groups = ref<ChannelGroup[]>([])
const ready = ref(false)
const loadFailed = ref(false)
const opened = ref(true)
const editor = ref<HTMLDialogElement>()
const input = ref<HTMLInputElement>()
const draft = ref('')
const selected = ref<ChannelGroup>()
const deleting = ref(false)
const storage = 'casterwall.channel-groups.' + props.owner
const streams = computed(() => new Map(props.live.map(c => [c.broadcaster_id,c])))
const displayStreams = computed<Map<string,Channel>>(previous => props.grabbing && previous ? previous : streams.value)
const channels = computed(() => new Map([...props.offline,...props.live].map(c => [c.broadcaster_id,c])))
const rows = computed(() => groups.value.map(group => {
  const members = group.members.map(saved => {
    const current = channels.value.get(saved.broadcaster_id)
    return {...saved,...current,live:displayStreams.value.has(saved.broadcaster_id)}
  })
  members.sort((a,b) => Number(b.live) - Number(a.live))
  return {group,members,count:members.filter(member => member.live).length}
}))

const groupSort = computed(() => props.target?.member ? undefined : props.target?.sort)
function memberSort(id:string) {
  return props.target?.id === id && props.target.member ? props.target.sort : undefined
}
function displacement(index:number, sort:GroupTarget['sort']) {
  if (!sort) return
  const {from,to,height,delta} = sort
  const y = index === from ? delta : index > from && index <= to ? -height : index < from && index >= to ? height : 0
  return {transform:`translateY(${y}px)`}
}

function liveLogins(id:string) {
  return groups.value.find(group => group.id === id)?.members.flatMap(member => {
    const stream = streams.value.get(member.broadcaster_id)
    return stream ? [stream.login] : []
  })
}
function removeMember(group:ChannelGroup,id:string) {
  const index = group.members.findIndex(member => member.broadcaster_id === id)
  if (index < 0) return false
  group.members.splice(index,1)
  return true
}
function drop(target:GroupTarget,item:DragItem) {
  if (ready.value) dropInto(groups.value,target,item)
}
let firstClick:EventTarget | null = null
function clickMember(event:MouseEvent,login:string) {
  if (event.detail === 0) emit('choose',login)
  if (event.detail === 1) firstClick = event.currentTarget
}
function offerChannel(event:MouseEvent | KeyboardEvent, channel:Member) {
  const { broadcaster_id,login,name } = channel
  const item = {type:'channel',channel:{broadcaster_id,login,name},name} as const
  offer(event,'Add stream',() => emit('add',item),groups.value.map(group => ({
    id:group.id,
    name:group.name,
    get joined() { return group.members.some(member => member.broadcaster_id === broadcaster_id) },
    toggle() {
      if (!ready.value || !groups.value.includes(group)) return
      if (!removeMember(group,broadcaster_id)) drop({id:group.id},item)
    }
  })),login)
}
const members = computed(() => groups.value.flatMap(group => group.members))
defineExpose({liveLogins,drop,offerChannel,members,ready,loadFailed,load})

function failed() {
  showSaved()
  loadFailed.value = !ready.value
  emit('notify',t('Could not read or write your groups. Check the data folder and free space.'))
}
function receive(event:Event) {
  const data = (event as CustomEvent).detail
  if (data.owner !== props.owner) return
  if (data.error) return failed()
  if (!ready.value && Array.isArray(data.groups)) {
    groups.value = data.groups
    ready.value = true
  }
}
function load() {
  loadFailed.value = false
  try {
    if (window.casterChannelGroups) window.casterChannelGroups(props.owner,null)
    else if (window.ipc) window.addEventListener('cw-ready',load,{once:true})
    else {
      groups.value = JSON.parse(localStorage.getItem(storage) || '[]')
      ready.value = true
    }
  } catch { failed() }
}
onMounted(() => {
  window.addEventListener('cw-channel-groups',receive)
  load()
})
onBeforeUnmount(() => {
  window.removeEventListener('cw-ready',load)
  window.removeEventListener('cw-channel-groups',receive)
})
watch(groups,(value,previous) => {
  if (!ready.value || value !== previous) return
  try {
    if (new TextEncoder().encode(JSON.stringify(value)).length > 4 * 1024 * 1024 - 256) return failed()
    if (window.casterChannelGroups) window.casterChannelGroups(props.owner,value)
    else localStorage.setItem(storage,JSON.stringify(value))
  } catch { failed() }
},{deep:true})

function edit(group?:ChannelGroup, remove = false) {
  selected.value = group
  draft.value = group?.name ?? ''
  deleting.value = remove
  editor.value?.showModal()
  nextTick(() => input.value?.select())
}
function submit() {
  const name = draft.value.trim()
  if (!name) return
  if (selected.value) {
    if (deleting.value) groups.value.splice(groups.value.indexOf(selected.value),1)
    else selected.value.name = name
  } else {
    groups.value.push({id:crypto.randomUUID(),name,collapsed:false,members:[]})
    opened.value = true
  }
  if (!deleting.value) showSaved(selected.value?.id ?? groups.value.at(-1)!.id)
  editor.value?.close()
}
</script>

<template>
  <section :aria-label="t('Groups')" class="my-groups">
    <div class="group-line">
      <h2><button :aria-expanded="opened" @click="opened = !opened"><Users :size="17"/>{{ t('Groups') }}<ChevronRight class="chevron" :size="14"/></button></h2>
      <button :title="t('New group')" :aria-label="t('New group')" :disabled="!ready" @click="edit()"><Plus :size="17"/></button>
    </div>
    <div v-show="opened" class="group-contents" :class="{sorting:groupSort}">
      <p v-if="!groups.length" class="account-note">{{ t('Press + to add a group, then drag channels in.') }}</p>
      <div v-for="({group,members,count}, index) in rows" :key="group.id" :data-channel-group="group.id"
        :class="{destination:target?.id === group.id && drag?.type === 'channel' && drag.from !== group.id && !target.member}">
        <div class="group-block" :class="{moving:groupSort?.from === index}" :style="displacement(index,groupSort)">
          <div class="group-line">
            <button class="group-title" @contextmenu="offer($event,'Add stream',() => emit('add',{type:'group',id:group.id,name:group.name}))" :title="t('{a} · drag to the stream wall or to reorder among groups', { a: group.name })" :aria-expanded="!group.collapsed"
              @pointerdown="emit('grab',$event,{type:'group',id:group.id,name:group.name})" @dragstart.prevent @click="group.collapsed = !group.collapsed">
              <ChevronRight class="chevron" :size="14"/><strong>{{ group.name }}</strong>
              <small :title="t('{a} live of {b}', { a: count, b: members.length })" :aria-label="t('{a} live of {b}', { a: count, b: members.length })">{{ count }}/{{ members.length }}</small>
            </button>
            <button :title="t('Rename group')" :aria-label="t('Rename group')" @click="edit(group)"><Check v-if="saved === group.id" :size="14" :aria-label="t('Saved')"/><Pencil v-else :size="14"/></button>
            <button :title="t('Delete group')" :aria-label="t('Delete group')" @click="edit(group,true)"><Trash :size="14"/></button>
          </div>
          <ul v-if="!group.collapsed" :class="{'member-sorting':memberSort(group.id)}">
            <li v-if="!members.length" class="empty-group">{{ t('Drag channels here') }}</li>
            <li v-for="(member,index) in members" :key="member.broadcaster_id" class="member" :data-member="member.broadcaster_id" :data-live="member.live"
              :class="{destination:drag?.type === 'channel' && drag.from !== group.id && target?.id === group.id && target.member === member.broadcaster_id}">
              <div class="group-line member-content" :class="{moving:memberSort(group.id)?.from === index}" :style="displacement(index,memberSort(group.id))">
                <button class="member-name" @contextmenu="offerChannel($event,member)" @keydown.shift.f10="offerChannel($event,member)" :class="{offline:!member.live}" :title="member.name + ' @' + member.login"
                  @pointerdown="emit('grab',$event,{type:'channel',channel:member,name:member.name,avatar:member.avatar,from:group.id})"
                  @dragstart.prevent @click="clickMember($event,member.login)" @dblclick="$event.currentTarget === firstClick && emit('choose',member.login)">
                  <span class="avatar">{{ member.name.slice(0,1) }}<img v-if="member.avatar" :src="member.avatar" alt="" loading="lazy" referrerpolicy="no-referrer"/></span>
                  <span>{{ member.name }}</span><i :class="{live:member.live}" :aria-label="member.live ? t('Live') : t('Not live')"></i>
                </button>
                <button :title="t('Remove member')" :aria-label="t('Remove {a}', { a: member.name })" @click="removeMember(group,member.broadcaster_id)"><X :size="14"/></button>
              </div>
            </li>
          </ul>
        </div>
      </div>
    </div>
    <dialog ref="editor" aria-labelledby="group-action">
      <form @submit.prevent="submit">
        <h3 id="group-action">{{ deleting ? t('Delete group') : selected ? t('Rename group') : t('New group') }}</h3>
        <p v-if="deleting">{{ t('Delete “{a}”? Followed channels and the stream wall are kept.', { a: draft }) }}</p>
        <input v-else ref="input" v-model="draft" :aria-label="t('Name of my group')" :placeholder="t('Group name')" maxlength="60" autocomplete="off" autofocus/>
        <div>
          <EditAction @click="editor?.close()"/>
          <EditAction save :label="deleting ? t('Delete') : undefined" :disabled="!draft.trim()"/>
        </div>
      </form>
    </dialog>
  </section>
</template>

<style scoped>
.group-block { display:flow-root; }
.sorting,.member-sorting { cursor:grabbing; }
.sorting .group-block,.member-sorting .member-content { pointer-events:none; }
.moving { position:relative; z-index:1; background:var(--surface); border-radius:6px; box-shadow:0 4px 12px var(--shadow-subtle); }
.moving button:focus-visible { outline:none; }
@media (prefers-reduced-motion: no-preference) {
  .sorting .group-block:not(.moving),.member-sorting .member-content:not(.moving) { transition:var(--reorder-motion); }
}
.my-groups { overflow-anchor:none; padding: 9px 3px; border-bottom: 1px solid var(--border); }
.group-line { display:flex; align-items:center; }
h2 { font-size:14px; margin:0; flex:1; }
.group-line button { display:flex; align-items:center; gap:6px; flex:none; background:transparent; border:0; color:var(--muted); min-height:30px; padding:5px 6px; }
.group-line h2 button { width:100%; color:var(--accent); min-height:36px; }
.group-line button:hover,.group-line button:focus-visible,.destination { background:var(--selected-surface); color:var(--accent); }
.destination { border-radius:6px; outline:1px solid var(--accent); outline-offset:-1px; }
[aria-expanded=true] .chevron { transform:rotate(90deg); }
.group-line .group-title,.group-line .member-name { min-width:0; flex:1; color:inherit; cursor:grab; user-select:none; -webkit-user-select:none; touch-action:pan-y; }
.group-title strong,.member-name span:nth-child(2) { flex:1; text-align:start; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; font-size:14px; }
.group-title small { font-size:12px; color:var(--muted); font-variant-numeric:tabular-nums; }
.member { margin-left:18px; }
.member-name .avatar { width:24px; height:24px; font-size:12px; }
.member-name i { flex:none; width:8px; height:8px; border-radius:50%; border:1px solid var(--muted); }
.member-name .live { background:var(--live-indicator); border:0; }
.empty-group { margin:3px 5px 6px 24px; border:1px dashed var(--border); border-radius:6px; padding:8px; color:var(--muted); font-size:12px; text-align:center; }
dialog { background:var(--surface); color:inherit; border:1px solid var(--border); border-radius:12px; padding:20px; width:340px; }
dialog::backdrop { background:var(--overlay); }
h3 { margin:0 0 16px; font-size:17px; }
dialog input { width:100%; }
dialog p { overflow-wrap:anywhere; }
form div { display:flex; justify-content:flex-end; align-items:center; gap:8px; }
form div { margin-top:18px; }
</style>
