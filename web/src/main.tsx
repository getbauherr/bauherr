import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { createBrowserRouter, RouterProvider } from 'react-router'
import { connectRouter } from './api/navigate'
import { Toaster } from './components/ui/sonner'
import { routes } from './router'
import './fonts.css'
import './tokens.css'
import './tailwind.css'

const router = createBrowserRouter(routes)
const RELOADED = 'bauherr-preload-reloaded'

window.addEventListener('vite:preloadError', (event) => {
  if (sessionStorage.getItem(RELOADED)) return
  event.preventDefault()
  sessionStorage.setItem(RELOADED, '1')
  window.location.reload()
})
window.addEventListener('load', () => setTimeout(() => sessionStorage.removeItem(RELOADED), 10_000))

connectRouter({ navigate: (to, options) => router.navigate(to, options), revalidate: () => router.revalidate() })

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <RouterProvider router={router} />
    <Toaster />
  </StrictMode>,
)
