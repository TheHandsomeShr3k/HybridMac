// Run from the repository root with swift tools/macos/tests/FrameMotion.swift. Needs a graphics chip, but no game.
// After WinMac v0.1.15 (667c877; the same licence, see NOTICE), cut down to what this fork has: which motion vectors frame generation
// gets, and what the guard makes of a made picture. Compiles the Metal source as it stands in the bridge.
import Foundation
import Metal

let bridge = try String(contentsOfFile: "tools/macos/metal-bridge.sh", encoding: .utf8)
let start = bridge.range(of: "static id<MTLComputePipelineState> mfx_fg_snap_pipeline(int depth_is_r32f)\n{")!
let lines = bridge[start.upperBound...].components(separatedBy: "NSError *err")[0]
// The guard's own lines come from the file that the bridge takes in at the end of this text.
let source = try (lines + String(contentsOfFile: "tools/metal/bridge/fg-guard.h", encoding: .utf8)).components(separatedBy: "\n").compactMap { line -> String? in
  let literal = line.trimmingCharacters(in: .whitespaces)
  guard literal.hasPrefix("@\"") else { return nil }
  return try JSONDecoder().decode(String.self, from: Data(literal.dropFirst().utf8))
}.joined()
guard let d = MTLCreateSystemDefaultDevice(), let q = d.makeCommandQueue() else { fatalError("Metal device required") }
let library = try d.makeLibrary(source: source, options: nil)
let region = MTLRegionMake2D(0, 0, 4, 4)

func run(_ record: (MTLCommandBuffer) -> Void) {
  let cb = q.makeCommandBuffer()!
  record(cb)
  cb.commit()
  cb.waitUntilCompleted()
  precondition(cb.status == .completed)
}
func texture(_ format: MTLPixelFormat, _ usage: MTLTextureUsage) -> MTLTexture {
  let t = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: format, width: 4, height: 4, mipmapped: false)
  t.usage = usage
  t.storageMode = .shared
  return d.makeTexture(descriptor: t)!
}

// Pixel 10 is a near thing that moves by 3. Pixel 12 has no motion (the title's -10000), pixel 15 a valid one of the road beside it.
let textures = [MTLPixelFormat.r32Float, .rg32Float, .r32Float, .rg32Float].map { texture($0, [.shaderRead, .shaderWrite]) }
let snap = try d.makeComputePipelineState(function: library.makeFunction(name: "fg_snap_r32f_mv")!)
_ = try d.makeComputePipelineState(function: library.makeFunction(name: "fg_snap_depth_mv")!)
for reversed: UInt32 in [0, 1] {
  var depth = [Float](repeating: 0.5, count: 16)
  depth[10] = reversed == 1 ? 0.9 : 0.1
  var motion = [Float](repeating: 1, count: 32)
  motion[20] = 3
  motion[24] = -10000
  for mode: UInt32 in [0, 1, 2] {
    textures[0].replace(region: region, mipmapLevel: 0, withBytes: depth, bytesPerRow: 16)
    textures[1].replace(region: region, mipmapLevel: 0, withBytes: motion, bytesPerRow: 32)
    run { cb in
      let enc = cb.makeComputeCommandEncoder()!
      enc.setComputePipelineState(snap)
      for (i, t) in textures.enumerated() { enc.setTexture(t, index: i) }
      let args: [UInt32] = [4, 4, Float(1).bitPattern, Float(1).bitPattern, reversed, mode]
      enc.setBytes(args, length: 24, index: 0)
      enc.dispatchThreads(MTLSizeMake(4, 4, 1), threadsPerThreadgroup: MTLSizeMake(4, 4, 1))
      enc.endEncoding()
    }
    var out = [Float](repeating: 0, count: 32)
    textures[3].getBytes(&out, bytesPerRow: 32, from: region, mipmapLevel: 0)
    precondition(out[24] == (mode == 0 ? -10000 : 3), "missing motion, mode \(mode): \(out[24])")
    precondition(out[30] == (mode == 1 ? 3 : 1), "valid motion, mode \(mode): \(out[30])")
  }
}
print("Motion vectors for frame generation: ok")

// The made picture and the real ones before and after it. Columns: an echo, real motion, a bright marking, what stands still.
let state = MTLRenderPipelineDescriptor()
state.vertexFunction = library.makeFunction(name: "fg_guard_vertex")
state.fragmentFunction = library.makeFunction(name: "fg_guard_fragment")
state.colorAttachments[0].pixelFormat = .bgra8Unorm
let guardState = try d.makeRenderPipelineState(descriptor: state)
let planes = (0...3).map { _ in texture(.bgra8Unorm, [.shaderRead, .renderTarget]) }
let values: [[UInt8]] = [[175, 130, 250, 42], [90, 10, 80, 42], [94, 240, 85, 42]]
for (i, row) in values.enumerated() {
  planes[i].replace(region: region, mipmapLevel: 0, withBytes: (0..<64).map { row[($0 / 4) % 4] }, bytesPerRow: 16)
}
for var linear: UInt32 in [0, 1] {
  run { cb in
    let pass = MTLRenderPassDescriptor()
    pass.colorAttachments[0].texture = planes[3]
    pass.colorAttachments[0].storeAction = .store
    let enc = cb.makeRenderCommandEncoder(descriptor: pass)!
    enc.setRenderPipelineState(guardState)
    for i in 0..<3 { enc.setFragmentTexture(planes[i], index: i) }
    enc.setFragmentBytes(&linear, length: 4, index: 0)
    enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
    enc.endEncoding()
  }
  var out = [UInt8](repeating: 0, count: 64)
  planes[3].getBytes(&out, bytesPerRow: 16, from: region, mipmapLevel: 0)
  precondition([out[0], out[4], out[8], out[12]] == [92, 130, 250, 42], "guard: \(out[0...15])")
}
print("Guard of the made picture: ok")
