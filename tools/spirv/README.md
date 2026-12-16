# Vulkan shader generation

The Vulkan backend embeds the engine and built-in layers' SPIR-V. Rebuild it
after changing Vulkan GLSL, its prelude, program declarations, projections,
property order or the generator. Install the Vulkan SDK (1.4.363.0) and put
`glslc`, `spirv-opt` and `spirv-val` on `PATH`. From the workspace root run

```sh
mise run generate:spirv
cargo nextest run -p mln-rs-vulkan -p mln-rs-glsl
```

Commit the generated index and Brotli files under
`crates/backends/vulkan/src/spirv` together with the sources. Remove obsolete
packs when deleting or renaming a program. The generator targets Vulkan 1.0,
canonicalizes IDs so similar modules compress together, and validates each
module. Compiler versions can change the bytes.

These modules target SPIR-V 1.0 with the storage buffer extension the backend
already enables. The Vulkan driver compiles them for its GPU when building
pipelines. Device-specific pipeline caches stay local.

## Variants

Projection, terrain and program defines can change the stage interfaces. Each
combination gets a pair of modules. For up to three paint properties, Naga
compiles each vertex layout separately so the GPU can omit unused inputs. Naga's
SPIR-V writer requires all constants to be resolved, so `glslc` compiles larger
property sets into a shared pair with Vulkan specialization constants. Constant
0 is a 32-bit mask with one bit per property in declaration order. A set bit
selects the uniform. The pipeline supplies a zero-stride vertex binding for
inputs that are still declared but unused by the specialization.

Keep property guards outside `void main()` for declarations only. Inside `main`,
use a single `#if defined(HAS_UNIFORM_u_color)` or its negation, optionally with
`#else`. The generator also accepts `#ifdef` and `#ifndef`. Declare shared
locals before the guard and assign them in each arm. Put other preprocessor
conditions around the guard. The generator turns these guards into ordinary GLSL
branches for specialization.

The backend checks a fingerprint of the composed sources and variant layout
before using a pack. It decompresses the pack on first use of a variant and
caches only that pair. Plugins, extra named defines and unmatched sources use
naga. The Vulkan tests check every map variant so stale packs cannot silently
pass through the fallback in CI.
