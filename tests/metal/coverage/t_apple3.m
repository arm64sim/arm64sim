// x86Sim MetalCoverage: what a GPU of family Apple3 adds to Apple2. A device build is told its GPU is one (simshim.c,
// shim_family; X86SIM_METAL_APPLE3=1 for this app), so each should work. Apple's simulator client still refuses two of
// them, whatever the family (REFUSED, as on a Mac): tessellation and textures wider than 8192.
// Not here: base vertex and instance, indirect draws and colour resolves (t_render.m).
#import "mtlcov.h"

#define CLAIM_APPLE3() MC_CLAIM([dev supportsFamily:MTLGPUFamilyApple3])
static NSString* const SRC = MC_MSL
	"struct VO { float4 p [[position]]; float2 uv; };\n"
	"vertex VO vquad(uint v [[vertex_id]], constant float& z [[buffer(0)]]) {\n"
	"  float2 p = float2((v & 1) ? 1.0 : -1.0, (v & 2) ? 1.0 : -1.0); VO o; o.p = float4(p, z, 1); o.uv = p * 0.5 + 0.5; return o; }\n"
	"fragment float4 shadow(VO i [[stage_in]], depth2d<float> d [[texture(0)]], sampler s [[sampler(0)]]) {\n"
	"  float r = d.sample_compare(s, i.uv, i.uv.x < 0.5 ? 0.25 : 0.75); return float4(r, r, r, 1); }\n"
	"fragment float4 texarray(VO i [[stage_in]], array<texture2d<float>, 4> t [[texture(0)]]) {\n"
	"  return t[int(i.uv.x * 4)].read(uint2(0)); }\n"
	"fragment float4 wide(VO i [[stage_in]], texture2d<float> t [[texture(0)]]) { return t.read(uint2(16383, 0)); }\n"
	"struct CP { float4 p [[attribute(0)]]; };\n"
	"struct PI { patch_control_point<CP> cp; };\n"
	"[[patch(triangle, 3)]] vertex VO tess(PI i [[stage_in]], float3 b [[position_in_patch]]) {\n"
	"  VO o; o.p = i.cp[0].p * b.x + i.cp[1].p * b.y + i.cp[2].p * b.z; o.uv = 0; return o; }\n"
	"fragment float4 red(VO i [[stage_in]]) { return float4(1, 0, 0, 1); }\n";

static id<MTLTexture> target(id<MTLDevice> dev) {
	return mc_tex(dev, MTLPixelFormatRGBA8Unorm, 64, 64, MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead);
}
static id<MTLTexture> depth(id<MTLDevice> dev, NSUInteger samples) {
	MTLTextureDescriptor* d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatDepth32Float width:64 height:64 mipmapped:NO];
	d.storageMode = MTLStorageModePrivate; d.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
	if (samples > 1) { d.textureType = MTLTextureType2DMultisample; d.sampleCount = samples; }
	return [dev newTextureWithDescriptor:d];
}
static MTLRenderPassDescriptor* pass(id<MTLTexture> t) {
	MTLRenderPassDescriptor* p = [MTLRenderPassDescriptor renderPassDescriptor];
	p.colorAttachments[0].texture = t;
	p.colorAttachments[0].loadAction = MTLLoadActionClear;
	p.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 1, 1);
	p.colorAttachments[0].storeAction = MTLStoreActionStore;
	return p;
}
// one quad with fragment `fs` and what `set` binds into a new target
static NSString* drawn(id<MTLDevice> dev, NSString* fs, id<MTLTexture>* out, void (^set)(id<MTLRenderCommandEncoder>)) {
	NSError* err = nil;
	id<MTLRenderPipelineState> p = mc_rps(dev, SRC, @"vquad", fs, MTLPixelFormatRGBA8Unorm, &err);
	if (!p) return [NSString stringWithFormat:@"no pipeline: %@", err.localizedDescription];
	id<MTLCommandBuffer> cb = [mc_queue(dev) commandBuffer];
	id<MTLRenderCommandEncoder> re = [cb renderCommandEncoderWithDescriptor:pass(*out = target(dev))];
	float z = 0.5f;
	[re setRenderPipelineState:p]; [re setVertexBytes:&z length:4 atIndex:0];
	set(re);
	[re drawPrimitives:MTLPrimitiveTypeTriangleStrip vertexStart:0 vertexCount:4];
	[re endEncoding];
	return mc_run(cb);
}
// `d` compared as a shadow map: the left half asks at 0.25, the right at 0.75. The two colours, 0 or 255 each
static NSString* compared(id<MTLDevice> dev, id<MTLTexture> d, int* left, int* right) {
	MTLSamplerDescriptor* sd = [MTLSamplerDescriptor new];
	sd.compareFunction = MTLCompareFunctionLessEqual;
	id<MTLSamplerState> s = [dev newSamplerStateWithDescriptor:sd];
	id<MTLTexture> t = nil;
	NSString* e = drawn(dev, @"shadow", &t, ^(id<MTLRenderCommandEncoder> re) {
		[re setFragmentTexture:d atIndex:0]; [re setFragmentSamplerState:s atIndex:0];
	});
	if (!e) { *left = mc_texel_rgba8(t, 8, 32) & 255; *right = mc_texel_rgba8(t, 56, 32) & 255; }
	return e;
}

MC_TEST(apple3, sample_compare, "MTLSamplerDescriptor compareFunction") {
	CLAIM_APPLE3();
	id<MTLTexture> d = depth(dev, 1);
	MTLRenderPassDescriptor* rp = [MTLRenderPassDescriptor renderPassDescriptor];
	rp.depthAttachment.texture = d; rp.depthAttachment.clearDepth = 0.5;
	rp.depthAttachment.loadAction = MTLLoadActionClear; rp.depthAttachment.storeAction = MTLStoreActionStore;
	id<MTLCommandBuffer> cb = [mc_queue(dev) commandBuffer];
	[[cb renderCommandEncoderWithDescriptor:rp] endEncoding];
	NSString* e = mc_run(cb);
	int l = -1, r = -1;
	if (!e) e = compared(dev, d, &l, &r);
	MC_CHECK(!e, @"%@", e);
	MC_CHECK(l == 255 && r == 0, @"0.25 <= 0.5 gives %d (want 255), 0.75 <= 0.5 gives %d (want 0)", l, r);
	return MC_PASS;
}

MC_TEST(apple3, depth_resolve, "MTLRenderPassDepthAttachmentDescriptor depthResolveFilter") {
	CLAIM_APPLE3();
	id<MTLTexture> ms = depth(dev, 4), d = depth(dev, 1);
	MTLRenderPassDescriptor* rp = [MTLRenderPassDescriptor renderPassDescriptor];
	rp.depthAttachment.texture = ms; rp.depthAttachment.resolveTexture = d; rp.depthAttachment.clearDepth = 0.5;
	rp.depthAttachment.depthResolveFilter = MTLMultisampleDepthResolveFilterMin;
	rp.depthAttachment.loadAction = MTLLoadActionClear; rp.depthAttachment.storeAction = MTLStoreActionMultisampleResolve;
	id<MTLCommandBuffer> cb = [mc_queue(dev) commandBuffer];
	[[cb renderCommandEncoderWithDescriptor:rp] endEncoding];
	NSString* e = mc_run(cb);
	int l = -1, r = -1;
	if (!e) e = compared(dev, d, &l, &r);
	MC_CHECK(!e, @"%@", e);
	MC_CHECK(l == 255 && r == 0, @"the resolved depth is not 0.5: %d (want 255), %d (want 0)", l, r);
	return MC_PASS;
}

MC_TEST(apple3, texture_array_argument, "MTLRenderCommandEncoder setFragmentTextures:withRange:") {
	CLAIM_APPLE3();
	id<MTLTexture> t[4], o = nil;
	uint32_t c[4] = { 0xff0000ff, 0xff00ff00, 0xffff0000, 0xffffffff };
	for (int i = 0; i < 4; i++) {
		t[i] = mc_tex(dev, MTLPixelFormatRGBA8Unorm, 1, 1, MTLTextureUsageShaderRead);
		[t[i] replaceRegion:MTLRegionMake2D(0, 0, 1, 1) mipmapLevel:0 withBytes:&c[i] bytesPerRow:4];
	}
	const id<MTLTexture>* all = t;
	NSString* e = drawn(dev, @"texarray", &o, ^(id<MTLRenderCommandEncoder> re) { [re setFragmentTextures:all withRange:NSMakeRange(0, 4)]; });
	MC_CHECK(!e, @"%@", e);
	for (int i = 0; i < 4; i++)
		MC_CHECK(mc_texel_rgba8(o, 8 + i * 16, 32) == c[i], @"texture %d reads %08x, want %08x", i, mc_texel_rgba8(o, 8 + i * 16, 32), c[i]);
	return MC_PASS;
}

MC_TEST(apple3, texture_16384, "MTLTextureDescriptor width") {
	CLAIM_APPLE3();
	id<MTLTexture> t = mc_tex(dev, MTLPixelFormatRGBA8Unorm, 16384, 1, MTLTextureUsageShaderRead), o = nil;
	MC_NOTNIL(t, nil);
	uint32_t c = 0xff00ff00;
	[t replaceRegion:MTLRegionMake2D(16383, 0, 1, 1) mipmapLevel:0 withBytes:&c bytesPerRow:4];
	NSString* e = drawn(dev, @"wide", &o, ^(id<MTLRenderCommandEncoder> re) { [re setFragmentTexture:t atIndex:0]; });
	MC_CHECK(!e, @"%@", e);
	NSUInteger w = mc_count_wrong_rgba8(o, c, 0);
	MC_CHECK(w == 0, @"%lu texels wrong", (unsigned long)w);
	return MC_PASS;
}

MC_TEST(apple3, tessellation_pipeline, "MTLRenderPipelineDescriptor maxTessellationFactor") {
	CLAIM_APPLE3();
	NSError* err = nil;
	id<MTLLibrary> l = mc_lib(dev, SRC, &err);
	MC_NOTNIL(l, err);
	MTLRenderPipelineDescriptor* d = [MTLRenderPipelineDescriptor new];
	d.vertexFunction = [l newFunctionWithName:@"tess"]; d.fragmentFunction = [l newFunctionWithName:@"red"];
	d.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
	d.vertexDescriptor.attributes[0].format = MTLVertexFormatFloat4;
	d.vertexDescriptor.layouts[0].stride = 16;
	d.vertexDescriptor.layouts[0].stepFunction = MTLVertexStepFunctionPerPatchControlPoint;
	d.maxTessellationFactor = 16;
	id<MTLRenderPipelineState> p = [dev newRenderPipelineStateWithDescriptor:d error:&err];
	MC_NOTNIL(p, err);
	return MC_PASS;
}
