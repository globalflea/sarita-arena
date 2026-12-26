// Probe q09: types, an enum, a class with a generic and a type-only export, bundled into q09.ts by esbuild.
export interface Line { sku: string; qty: number }
export type Sku = string;
export enum Grade { SINGLE, BULK }
export const gradeOf = (qty: number): Grade => (qty >= 3 ? Grade.BULK : Grade.SINGLE);
export class PriceList<T extends number> {
  constructor(private readonly table: Record<Sku, T>) {}
  get(sku: Sku): T { return this.table[sku] as T; }
}
