/** scripts/build.ts turns an imported PNG into a `data:` address. */
declare module "*.png" {
  const address: string;
  export default address;
}
