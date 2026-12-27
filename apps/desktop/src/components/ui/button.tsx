import { Button as ButtonPrimitive } from "@base-ui/react/button"
import { cva, type VariantProps } from "class-variance-authority"
import { cn } from "cn"

const buttonVariants = cva(
  "group/button inline-flex shrink-0 items-center justify-center rounded-md border border-transparent bg-clip-padding text-sm font-[550] whitespace-nowrap transition-[background-color,background-size,box-shadow,color,transform] duration-150 ease-out outline-none select-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 active:not-aria-[haspopup]:translate-y-px motion-reduce:transition-none motion-reduce:translate-none disabled:pointer-events-none disabled:opacity-50 aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 dark:aria-invalid:border-destructive/50 dark:aria-invalid:ring-destructive/40 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
  {
    variants: {
      variant: {
        default: "bg-primary text-primary-foreground shadow-btn-lift hover:bg-primary-hover",
        // The quiet button of the design: raised surface with a hairline.
        outline: "bg-card text-foreground shadow-outline hover:bg-muted aria-expanded:bg-muted dark:hover:bg-muted",
        secondary: "bg-secondary text-secondary-foreground hover:bg-[color-mix(in_srgb,var(--secondary),var(--foreground)_6%)] aria-expanded:bg-secondary",
        ghost: "text-muted-foreground hover:bg-accent hover:text-foreground aria-expanded:bg-accent aria-expanded:text-foreground aria-pressed:bg-accent aria-pressed:text-primary",
        // An item of the navigation column.
        nav: "text-foreground hover:bg-sidebar-accent aria-[current=page]:bg-card aria-[current=page]:shadow-raised aria-[current=page]:[&_svg]:text-primary",
        destructive: "bg-destructive/10 text-destructive hover:bg-destructive/20 focus-visible:ring-destructive/30",
        // An underline slides out from the left on hover (1px gradient background); the button background does not change.
        link: "bg-linear-to-r from-current to-current bg-size-[0%_1px] bg-position-[0_calc(100%-5px)] bg-no-repeat text-primary duration-200 hover:bg-size-[100%_1px] active:opacity-80",
        // On the dark "reading now" block.
        hero: "bg-white text-[#14203d] hover:bg-[#dce5ff] focus-visible:ring-white",
      },
      size: {
        default: "h-9 gap-2 px-4 text-sm has-data-[icon=inline-end]:pr-3.5 has-data-[icon=inline-start]:pl-3.5 [&_svg:not([class*='size-'])]:size-[17px]",
        xs: "h-6 gap-1 rounded-sm px-2 text-xs in-data-[slot=button-group]:rounded-md [&_svg:not([class*='size-'])]:size-3",
        sm: "h-8 gap-1.5 px-3 text-[13px] in-data-[slot=button-group]:rounded-md [&_svg:not([class*='size-'])]:size-3.5",
        lg: "h-11 gap-2 px-6 text-base",
        icon: "size-8 [&_svg:not([class*='size-'])]:size-[18px]",
        "icon-xs": "size-6 rounded-sm [&_svg:not([class*='size-'])]:size-3",
        "icon-sm": "size-7 [&_svg:not([class*='size-'])]:size-4",
        "icon-lg": "size-11 [&_svg:not([class*='size-'])]:size-5",
      },
    },
    compoundVariants: [
      // A link is inline text: as tall as the text, only the underline slides out.
      {
        variant: "link",
        className: "h-auto min-h-8 rounded-sm px-0.5 py-1 active:not-aria-[haspopup]:translate-y-0",
      },
    ],
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  }
)

function Button({
  className,
  variant = "default",
  size = "default",
  ...props
}: ButtonPrimitive.Props & VariantProps<typeof buttonVariants>) {
  return (
    <ButtonPrimitive
      data-slot="button"
      className={cn(buttonVariants({ variant, size, className }))}
      {...props}
    />
  )
}

export { Button, buttonVariants }
