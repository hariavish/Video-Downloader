#!/bin/bash
# Generates legitimate synthetic HLS test streams (FFmpeg test sources only) into ./hls-fixtures. Usage: bash make_hls_fixtures.sh /path/to/ffmpeg
FF="${1:-ffmpeg}"; OUT="$(dirname "$0")/hls-fixtures"; rm -rf "$OUT"; mkdir -p "$OUT"/{master,sepaudio,media,aes,drm,live}
SRC="-f lavfi -i testsrc2=size=1280x720:rate=25:duration=12 -f lavfi -i sine=frequency=440:duration=12"
# 1) master playlist, 3 resolutions, muxed audio
$FF -v error -y $SRC -filter_complex "[0:v]split=3[a][b][c];[a]scale=640:360[v0];[b]scale=1280:720[v1];[c]scale=1920:1080[v2]" \
  -map "[v0]" -map "[v1]" -map "[v2]" -map 1:a -map 1:a -map 1:a -c:v libx264 -preset ultrafast -b:v:0 400k -b:v:1 1200k -b:v:2 2500k -c:a aac -b:a 64k -g 50 \
  -f hls -hls_time 4 -hls_playlist_type vod -var_stream_map "v:0,a:0 v:1,a:1 v:2,a:2" -master_pl_name master.m3u8 -hls_segment_filename "$OUT/master/v%v_%03d.ts" "$OUT/master/v%v.m3u8"
# 2) master with SEPARATE audio rendition
$FF -v error -y $SRC -filter_complex "[0:v]split=2[a][b];[a]scale=640:360[v0];[b]scale=1280:720[v1]" \
  -map "[v0]" -map "[v1]" -map 1:a -c:v libx264 -preset ultrafast -b:v:0 400k -b:v:1 1200k -c:a aac -b:a 96k -g 50 \
  -f hls -hls_time 4 -hls_playlist_type vod -var_stream_map "v:0,agroup:aud v:1,agroup:aud a:0,agroup:aud,default:yes,name:English" -master_pl_name master.m3u8 -hls_segment_filename "$OUT/sepaudio/s%v_%03d.ts" "$OUT/sepaudio/s%v.m3u8"
# 3) single media playlist
$FF -v error -y $SRC -c:v libx264 -preset ultrafast -c:a aac -g 50 -f hls -hls_time 4 -hls_playlist_type vod -hls_segment_filename "$OUT/media/m_%03d.ts" "$OUT/media/index.m3u8"
# 4) AES-128 (standard, key served openly alongside the playlist)
head -c 16 /dev/urandom > "$OUT/aes/enc.key"; printf 'enc.key\n%s/aes/enc.key\n' "$OUT" > "$OUT/aes/keyinfo.txt"
$FF -v error -y $SRC -c:v libx264 -preset ultrafast -c:a aac -g 50 -f hls -hls_time 4 -hls_playlist_type vod -hls_key_info_file "$OUT/aes/keyinfo.txt" -hls_segment_filename "$OUT/aes/e_%03d.ts" "$OUT/aes/index.m3u8"
# 5) DRM-marked playlist (SAMPLE-AES): metadata only, segments are not real
cp "$OUT/media/index.m3u8" "$OUT/drm/index.m3u8"; sed -i 's#^\#EXT-X-VERSION.*#&\n\#EXT-X-KEY:METHOD=SAMPLE-AES,URI="skd://key",KEYFORMAT="com.apple.streamingkeydelivery",KEYFORMATVERSIONS="1"#' "$OUT/drm/index.m3u8"
# 6) live playlist (no ENDLIST)
grep -v ENDLIST "$OUT/media/index.m3u8" > "$OUT/live/index.m3u8"; cp "$OUT"/media/m_*.ts "$OUT/live/"
# 7) not a playlist
echo "<html>not hls</html>" > "$OUT/notplaylist.m3u8"
# direct media file
$FF -v error -y $SRC -c:v libx264 -preset ultrafast -c:a aac -movflags +faststart "$OUT/direct.mp4"
echo fixtures ready: $(du -sh "$OUT" | cut -f1)
