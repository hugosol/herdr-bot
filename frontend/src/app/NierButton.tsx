import type { ComponentProps } from 'react'

type Props = ComponentProps<'button'> & { variant?: 'primary' | 'secondary' | 'quiet' }

export function NierButton({ variant = 'secondary', className, type = 'button', ...props }: Props) {
  return <button type={type} className={className ? `nier-button ${className}` : 'nier-button'} data-variant={variant} {...props} />
}
