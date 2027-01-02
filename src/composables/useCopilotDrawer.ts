/** 纯 UI 状态：控制全局右侧推挤式 Copilot 侧边栏（CopilotDrawer）开关。 */

import { ref } from 'vue'

const drawerOpen = ref(false)

function openCopilotDrawer(): void {
  drawerOpen.value = true
}

export function closeCopilotDrawer(): void {
  drawerOpen.value = false
}

export function toggleCopilotDrawer(): void {
  drawerOpen.value = !drawerOpen.value
}

export function useCopilotDrawer() {
  return {
    open: drawerOpen,
    openCopilotDrawer,
    closeCopilotDrawer,
    toggleCopilotDrawer,
  }
}
