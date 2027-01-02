/** 控制顶部课本选择按钮弹出的居中悬浮书架小界面（样式对齐 SettingsModal）。 */

import { ref } from 'vue'

const bookshelfModalOpen = ref(false)

export function openBookshelfModal(): void {
  bookshelfModalOpen.value = true
}

export function closeBookshelfModal(): void {
  bookshelfModalOpen.value = false
}

export function useBookshelfModal() {
  return {
    open: bookshelfModalOpen,
    openBookshelfModal,
    closeBookshelfModal,
  }
}
