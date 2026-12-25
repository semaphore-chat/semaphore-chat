// ts-jest, compiling file by file (tsconfig.test.json), with the guards it
// adds to decorator type metadata kept out of coverage. Without the type
// checker it cannot tell an imported type from a class, so it emits
// `typeof (_a = typeof X !== "undefined" && X) === "function" ? _a : Object`:
// thousands of branches no test can reach.
const tsJest = require('ts-jest').default;

// The start of one guard. The mark must sit on the ternary itself: the
// coverage instrumenter ignores one on the surrounding `__metadata` call.
const GUARD = /typeof \(_\w+ = typeof /g;

module.exports = {
  createTransformer(options) {
    const transformer = tsJest.createTransformer(options);
    return {
      process(source, path, transformOptions) {
        const result = transformer.process(source, path, transformOptions);
        return {
          ...result,
          code: result.code.replace(GUARD, '/* istanbul ignore next */ $&'),
        };
      },
      // The suffix keeps Jest from reusing output compiled without the marks
      getCacheKey: (...args) => `${transformer.getCacheKey(...args)}-noguards`,
    };
  },
};
