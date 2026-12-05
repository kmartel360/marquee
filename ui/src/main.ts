import { createPinia } from 'pinia'
import { createApp } from 'vue'
import { installGlobalErrorLogging } from '@/lib/logger'
import App from './App.vue'
import router from './router'
import './assets/index.css'

const app = createApp(App)
installGlobalErrorLogging(app)
app.use(createPinia())
app.use(router)
app.mount('#app')
