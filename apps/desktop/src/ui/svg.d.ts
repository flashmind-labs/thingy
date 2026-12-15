// An SVG file imported as its markup: build.mjs and tests/ts.mjs load it as text.
declare module "*.svg" {
  const markup: string;
  export default markup;
}
