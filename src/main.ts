import { createApp } from 'vue'
import { createPinia } from 'pinia'
import './styles/tokens.css'
import './styles/main.css'
import App from './App.vue'
import { initAppearance } from '@/composables/useAppearance'
import { initTheme } from '@/composables/useTheme'

initTheme()
initAppearance()

const app = createApp(App)
app.use(createPinia())
app.mount('#app')
