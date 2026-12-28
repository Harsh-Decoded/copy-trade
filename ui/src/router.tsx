// The path names the page inside the frame. An unknown path opens the Dashboard.
import { createRootRoute, createRoute, createRouter, Outlet } from '@tanstack/react-router'
import { Toaster } from '@/components/ui/toast'
import { TooltipProvider } from '@/components/ui/tooltip'
import { DashboardPage } from './pages/dashboard/DashboardPage'
import { LogsPage } from './pages/logs/LogsPage'
import { UsersPage } from './pages/users/UsersPage'
import { AppGate } from './shell/AppGate'

const rootRoute = createRootRoute({
  component: () => (
    <Toaster>
      <TooltipProvider delay={300}>
        <AppGate>
          <Outlet />
        </AppGate>
      </TooltipProvider>
    </Toaster>
  ),
  notFoundComponent: DashboardPage,
})

const routeTree = rootRoute.addChildren([
  createRoute({ getParentRoute: () => rootRoute, path: '/', component: DashboardPage }),
  createRoute({ getParentRoute: () => rootRoute, path: '/logs', component: LogsPage }),
  createRoute({ getParentRoute: () => rootRoute, path: '/users', component: UsersPage }),
])

export const router = createRouter({ routeTree, defaultPreload: false })

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router
  }
}
