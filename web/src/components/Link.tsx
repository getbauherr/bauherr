import { createContext, useContext, type ComponentProps } from 'react'
import { Link as RouterLink, useNavigation, useResolvedPath } from 'react-router'

type Props = Omit<ComponentProps<typeof RouterLink>, 'to'> & { href: string; scroll?: boolean }

const Target = createContext('')

export function useLinkStatus(): { pending: boolean } {
  const to = useResolvedPath(useContext(Target))
  const { state, location } = useNavigation()
  return { pending: state === 'loading' && location.pathname === to.pathname && location.search === to.search }
}

export default function Link({ href, scroll, children, ...rest }: Props) {
  return (
    <RouterLink to={href} preventScrollReset={scroll === false} {...rest}>
      <Target value={href}>{children}</Target>
    </RouterLink>
  )
}
