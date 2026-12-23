<script setup lang="ts">
import { CircleAlert } from 'pulsoicon-vue/icons/circle-alert'
import { RefreshCw } from 'pulsoicon-vue/icons/refresh-cw'
import { Download } from 'pulsoicon-vue/icons/download'
import { X } from 'pulsoicon-vue/icons/x'
import { locale, locales, t } from './i18n'
import ReleaseNotes from './ReleaseNotes.vue'
import { localizedNotes } from './releaseNotes'
import { computed, onBeforeUnmount, onMounted, ref, useTemplateRef } from 'vue'

type Phase = 'idle' | 'checking' | 'current' | 'available' | 'confirming' | 'cancelled' | 'downloading' | 'verifying' | 'installing' | 'error'
interface Status {
  phase: Phase
  version?: string
  dismissed?: boolean
  notes?: string
  message?: string
  received?: number
  total?: number
}

declare global {
  interface Window { casterDismissUpdate?: (version: string) => void }
}

defineProps<{ immersive: boolean }>()
const current = __APP_VERSION__
const dialog = useTemplateRef<HTMLDialogElement>('dialog')
const status = ref<Status>({ phase: 'idle' })
const release = ref<Status>()
const installFailure = ref<string>()
const dismissedVersion = ref<string>()
const notes = computed(() => localizedNotes(release.value?.notes ?? '', locales.find(item => item.tag === locale.value)?.name ?? 'English'))
let timer: number | undefined
let backgroundCheck = false
const interval = 30 * 60 * 1000
const phase = computed(() => status.value.phase)
const installing = computed(() => ['confirming', 'downloading', 'verifying', 'installing'].includes(phase.value))
const availableNotice = computed(() => release.value?.version && !release.value.dismissed &&
  release.value.version !== dismissedVersion.value && ['available', 'checking'].includes(phase.value))
const progressNotice = computed(() => ['downloading', 'verifying', 'installing'].includes(phase.value))
const percent = computed(() => status.value.total
  ? Math.min(100, Math.floor(100 * (status.value.received ?? 0) / status.value.total))
  : undefined)
const progress = computed(() => percent.value !== undefined
  ? percent.value + '%'
  : ((status.value.received ?? 0) / 1048576).toFixed(1) + ' MB')

function receive(event: Event) {
  const next = (event as CustomEvent<Status>).detail
  if (next.phase === 'cancelled') {
    dialog.value?.close()
    status.value = release.value ?? { phase: 'idle' }
    return
  }
  if (next.phase === 'error') {
    if (installing.value || (installFailure.value && !backgroundCheck)) {
      installFailure.value = next.message || t('Update failed. Try again later.')
    } else if (!installFailure.value && release.value && !dialog.value?.open) {
      status.value = release.value
      return
    }
  } else if (next.phase === 'current' ||
    (next.phase === 'available' && (!backgroundCheck || next.version !== release.value?.version))) {
    installFailure.value = undefined
  }
  status.value = next
  if (next.phase === 'available') {
    release.value = next
  } else if (next.phase === 'current') {
    release.value = undefined
  }
}
function check(background = false) {
  if (!window.casterAccount || installing.value || phase.value === 'checking') return
  backgroundCheck = background
  status.value = { phase: 'checking' }
  window.casterAccount('checkupdate')
}
function startup() {
  if (timer !== undefined || !window.casterAccount) return
  timer = window.setInterval(() => {
    if (!dialog.value?.open) check(true)
  }, interval)
  check()
}
function show() {
  if (!dialog.value?.open) dialog.value?.showModal()
}
function open() {
  show()
  check()
}
function dismiss() {
  installFailure.value = undefined
  const version = release.value?.version
  if (!version) return
  dismissedVersion.value = version
  window.casterDismissUpdate?.(version)
}
function install() {
  if (phase.value !== 'available' || !window.casterAccount) return
  installFailure.value = undefined
  status.value = { phase: 'confirming' }
  window.casterAccount('installupdate')
}
onMounted(() => {
  window.addEventListener('cw-update', receive)
  window.addEventListener('cw-ready', startup)
  startup()
})
onBeforeUnmount(() => {
  window.clearInterval(timer)
  window.removeEventListener('cw-ready', startup)
  window.removeEventListener('cw-update', receive)
})
defineExpose({ open, show, release })
</script>

<template>
  <aside v-if="!immersive && (installFailure || availableNotice || progressNotice)" class="update-notice"
    :aria-label="t('Check for updates')">
    <CircleAlert v-if="installFailure" :size="16" aria-hidden="true"/>
    <Download v-else :size="16" aria-hidden="true"/>
    <template v-if="installFailure">
      <strong class="failure-copy" role="status">{{ installFailure }}</strong>
      <button type="button" class="update-now retry" :disabled="phase === 'checking'" @click="check()">
        <RefreshCw :size="16" aria-hidden="true"/>{{ t('Retry') }}
      </button>
    </template>
    <template v-else-if="availableNotice">
      <strong role="status">{{ t('Version {a} is available', { a: release?.version }) }}</strong>
      <button type="button" class="update-now" :disabled="phase !== 'available'" @click="install">{{ t('Update now') }}</button>
    </template>
    <div v-else class="progress-copy">
      <div class="progress-label">
        <strong v-if="phase === 'downloading'">{{ t('Downloading {a}', { a: progress }) }}</strong>
        <strong v-else-if="phase === 'verifying'" role="status">{{ t('Verifying signature and version…') }}</strong>
        <strong v-else role="status">{{ t('Installing. Restarting shortly…') }}</strong>
        <span>{{ release?.version }}</span>
      </div>
      <progress v-if="phase === 'downloading'" :value="percent" max="100" :aria-label="t('Download progress')"/>
    </div>
    <button v-if="installFailure || availableNotice" type="button" class="dismiss"
      :aria-label="t('Close')" @click="dismiss"><X :size="16" aria-hidden="true"/></button>
  </aside>
  <dialog ref="dialog" class="about-dialog" aria-labelledby="update-title">
    <h1 id="update-title">{{ t('Check for updates') }}</h1>
    <div class="versions">
      <span>{{ t('Current version {a}', { a: current }) }}</span>
      <template v-if="release">
        <span aria-hidden="true">→</span>
        <strong>{{ t('New version {a}', { a: release.version }) }}</strong>
      </template>
    </div>
    <template v-if="release">
      <h2 id="notes-heading">{{ t('Release notes') }}</h2>
      <ReleaseNotes :key="release.version" :text="notes || t('This version has no release notes.')"/>
    </template>
    <div role="status">
      <p v-if="phase === 'checking'">{{ t('Checking for updates…') }}</p>
      <p v-else-if="phase === 'current'">{{ t('You have the latest version.') }}</p>
      <p v-else-if="phase === 'available'">{{ t('The app restarts after installing. Streams and chat will be interrupted.') }}</p>
      <p v-else-if="phase === 'confirming'">{{ t('Confirm the installation in the system dialog.') }}</p>
      <p v-else-if="phase === 'downloading'">
        {{ t('Downloading {a}', { a: progress }) }}
        <progress :value="status.total ? status.received : undefined" :max="status.total" :aria-label="t('Download progress')" />
      </p>
      <p v-else-if="phase === 'verifying'">{{ t('Verifying signature and version…') }}</p>
      <p v-else-if="phase === 'installing'">{{ t('Installing. Restarting shortly…') }}</p>
      <p v-else-if="phase === 'error'">{{ installFailure || status.message }}</p>
    </div>
    <div class="about-actions">
      <button @click="dialog?.close()">{{ installing ? t('Run in background') : phase === 'available' ? t('Later') : t('Close') }}</button>
      <button v-if="phase === 'available'" class="primary" @click="install">{{ t('Download, install and restart') }}</button>
      <button v-if="phase === 'error'" class="primary" @click="check()">{{ t('Retry') }}</button>
    </div>
  </dialog>
</template>

<style scoped>
.update-notice { position:fixed; right:8px; bottom:8px; z-index:8; display:flex; flex-wrap:wrap; gap:8px; align-items:center; max-width:calc(100% - 16px); padding:7px 8px 7px 14px; background:var(--toast-surface); color:var(--notification-text); border:1px solid var(--toast-border); border-radius:10px; font-size:14px; line-height:1.45; box-shadow:0 3px 12px var(--shadow-strong); }
.update-notice > svg { flex:none; color:var(--accent); }
.update-notice strong { color:inherit; }
.update-notice button { font-family:inherit; font-size:inherit; line-height:inherit; border:0; border-radius:5px; }
.update-now { background:var(--accent); color:var(--accent-text); padding:4px 9px; font-weight:600; }
.failure-copy { max-width: min(230px, 100%); overflow-wrap:anywhere; }
.retry { display:inline-flex; gap:5px; align-items:center; }
.update-now:disabled { opacity:.65; }
.dismiss { display:grid; place-items:center; width:25px; height:27px; padding:0; background:transparent; color:var(--muted); }
.dismiss:hover { background:var(--control-hover); color:var(--text); }
.progress-copy { width:min(230px, calc(100vw - 72px)); display:grid; gap:5px; }
.progress-label { display:flex; justify-content:space-between; gap:8px; }
.progress-label span { color:var(--muted); }
.update-notice progress { height:8px; }

dialog { width: min(440px, calc(100% - 32px)); overflow-wrap: anywhere; }
dialog:has(.notes) { width:min(600px,calc(100% - 32px)); }
.versions { display:flex; flex-wrap:wrap; align-items:center; gap:5px 10px; color:var(--muted); margin:10px 0 16px; font-size:14px; }
h2 { font-size:15px; margin:0 0 8px; }
[role=status] p { font-size:14px; line-height:1.5; }
strong { color: var(--accent); }
progress { width: 100%; accent-color: var(--accent); }
.about-actions { flex-wrap:wrap; gap: 10px; }
.primary { background: var(--accent); color: var(--background); }
</style>
