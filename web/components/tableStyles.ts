/**
 * Shared HeroUI <Table> classNames giving every data table the new design's
 * "card" look: a rounded, bordered white surface with a flat, uppercase header.
 * Applied across devices / assets / partners / quotations / antivirus / users
 * so the admin tables stay visually consistent.
 */
export const dataTableClassNames = {
  wrapper:
    "rounded-2xl border border-divider bg-background p-0 shadow-[0_1px_2px_rgba(20,20,40,0.05)]",
  th: "bg-default-100 text-default-500 text-[11px] font-semibold uppercase tracking-wider h-10 first:rounded-none last:rounded-none",
  td: "text-[13.5px] py-3",
};

/**
 * Shared <ModalFooter> look: gray strip separated by a divider, clipped to the
 * modal's rounded bottom corners. Variants prepend their own flex utilities.
 */
export const modalFooterClass =
  "rounded-b-large border-t border-divider bg-default-50 px-6 py-4";

/** 30px icon button in a table's actions column; disabled while locked. */
const rowActionBase =
  "grid h-[30px] w-[30px] place-items-center rounded-lg border border-transparent text-default-400 transition-colors disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:bg-transparent disabled:hover:text-default-400";

export const rowActionClass = `${rowActionBase} hover:bg-primary/10 hover:text-primary`;
export const rowActionDangerClass = `${rowActionBase} hover:bg-danger/10 hover:text-danger`;
