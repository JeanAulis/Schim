// ScreenCaptureKit's built-in recording output has no bitrate control.
// Feed manual presets directly to AVAssetWriter on a serial system queue.
#import <AVFoundation/AVFoundation.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>

API_AVAILABLE(macos(15.0))
@interface SchimMp4Writer : NSObject <SCStreamOutput>
@property(nonatomic, strong) AVAssetWriter *writer;
@property(nonatomic, strong) AVAssetWriterInput *video;
@property(nonatomic, strong) AVAssetWriterInput *audio;
@property(nonatomic, strong) AVAssetWriterInput *mic;
@property(nonatomic, strong) dispatch_queue_t queue;
@property(nonatomic) CMTime start;
@property(nonatomic) BOOL closed;
@end

@implementation SchimMp4Writer
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample
        ofType:(SCStreamOutputType)type {
    if (_closed || !CMSampleBufferDataIsReady(sample)) return;
    CMTime pts = CMSampleBufferGetPresentationTimeStamp(sample);
    if (!CMTIME_IS_NUMERIC(pts)) return;
    AVAssetWriterInput *input;
    switch (type) {
        case SCStreamOutputTypeScreen: {
            if (!CMSampleBufferGetImageBuffer(sample)) return;
            NSArray *attachments = (__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample, false);
            NSNumber *status = attachments.firstObject[SCStreamFrameInfoStatus];
            if (!status || status.integerValue != SCFrameStatusComplete) return;
            input = _video;
            if (!CMTIME_IS_VALID(_start)) {
                _start = pts;
                [_writer startSessionAtSourceTime:pts];
            }
            break;
        }
        case SCStreamOutputTypeAudio: input = _audio; break;
        case SCStreamOutputTypeMicrophone: input = _mic; break;
        default: return;
    }
    // Don't retain pending samples when the encoder falls behind.
    if (CMTIME_IS_VALID(_start) && CMTimeCompare(pts, _start) >= 0 &&
        _writer.status == AVAssetWriterStatusWriting && input.readyForMoreMediaData) {
        [input appendSampleBuffer:sample];
    }
}
@end

API_AVAILABLE(macos(15.0))
bool schim_configure_mp4(SCStreamConfiguration *cfg, int fps, SCRecordingOutputConfiguration *output,
                         bool hevc) {
    cfg.minimumFrameInterval = CMTimeMake(1, fps);
    cfg.pixelFormat = kCVPixelFormatType_32BGRA;
    AVVideoCodecType codec = hevc ? AVVideoCodecTypeHEVC : AVVideoCodecTypeH264;
    if (![output.availableVideoCodecTypes containsObject:codec]) return false;
    output.videoCodecType = codec;
    return true;
}

API_AVAILABLE(macos(15.0))
void *schim_attach_writer(SCStream *stream, SCStreamConfiguration *cfg,
                          SCRecordingOutputConfiguration *output, unsigned bitrate) {
    SchimMp4Writer *sink = [SchimMp4Writer new];
    sink.queue = dispatch_queue_create("schim.mp4", DISPATCH_QUEUE_SERIAL);
    sink.start = kCMTimeInvalid;
    sink.writer = [[AVAssetWriter alloc] initWithURL:output.outputURL fileType:AVFileTypeMPEG4 error:NULL];
    if (!sink.writer) return NULL;
    NSDictionary *video = @{
        AVVideoCodecKey: output.videoCodecType, AVVideoWidthKey: @(cfg.width),
        AVVideoHeightKey: @(cfg.height), AVVideoCompressionPropertiesKey: @{
            AVVideoAverageBitRateKey: @(bitrate),
            AVVideoExpectedSourceFrameRateKey: @(cfg.minimumFrameInterval.timescale),
            AVVideoAllowFrameReorderingKey: @NO
        }
    };
    NSDictionary *audio = @{
        AVFormatIDKey: @(kAudioFormatMPEG4AAC), AVSampleRateKey: @48000,
        AVNumberOfChannelsKey: @2, AVEncoderBitRateKey: @128000
    };
    for (NSNumber *kind in @[@(SCStreamOutputTypeScreen), @(SCStreamOutputTypeAudio),
                             @(SCStreamOutputTypeMicrophone)]) {
        SCStreamOutputType type = kind.integerValue;
        if (type == SCStreamOutputTypeAudio && !cfg.capturesAudio) continue;
        if (type == SCStreamOutputTypeMicrophone && !cfg.captureMicrophone) continue;
        BOOL screen = type == SCStreamOutputTypeScreen;
        AVMediaType media = screen ? AVMediaTypeVideo : AVMediaTypeAudio;
        NSDictionary *settings = screen ? video : audio;
        if (![sink.writer canApplyOutputSettings:settings forMediaType:media]) return NULL;
        AVAssetWriterInput *input = [AVAssetWriterInput assetWriterInputWithMediaType:media
                                                                      outputSettings:settings];
        input.expectsMediaDataInRealTime = YES;
        if (![sink.writer canAddInput:input]) return NULL;
        [sink.writer addInput:input];
        if (screen) sink.video = input;
        else if (type == SCStreamOutputTypeAudio) sink.audio = input;
        else sink.mic = input;
        if (![stream addStreamOutput:sink type:type sampleHandlerQueue:sink.queue error:NULL]) return NULL;
    }
    if (![sink.writer startWriting]) return NULL;
    return (__bridge_retained void *)sink;
}

API_AVAILABLE(macos(15.0))
bool schim_finish_writer(SchimMp4Writer *sink) {
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    dispatch_async(sink.queue, ^{
        sink.closed = YES;
        if (!CMTIME_IS_VALID(sink.start) || sink.writer.status != AVAssetWriterStatusWriting) {
            [sink.writer cancelWriting];
            dispatch_semaphore_signal(done);
            return;
        }
        // Extend the last frame through idle time without holding a copy.
        [sink.writer endSessionAtSourceTime:CMClockGetTime(CMClockGetHostTimeClock())];
        [sink.video markAsFinished];
        [sink.audio markAsFinished];
        [sink.mic markAsFinished];
        [sink.writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
    });
    return dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC)) == 0 &&
           sink.writer.status == AVAssetWriterStatusCompleted;
}
