package ui

import (
	"context"
	"encoding/json"
	"net"
	"time"

	"github.com/go-musicfox/go-musicfox/internal/desktop_lyrics"
	"github.com/go-musicfox/go-musicfox/internal/types"
	"github.com/go-musicfox/go-musicfox/utils/likelist"
)

type UdpLyricWord struct {
	Word      string `json:"word"`
	StartTime int64  `json:"start_time"`
	Duration  int64  `json:"duration"`
}

type UdpLyricPayload struct {
	Type        string      `json:"type"`
	Playing     bool        `json:"playing"`
	TimeMs      int64       `json:"time_ms"`
	Volume      int         `json:"volume"`
	Mode        string      `json:"mode"`
	Song        UdpSongInfo `json:"song"`
	CurrentLine UdpLineInfo `json:"current_line"`
	NextLine    UdpLineInfo `json:"next_line"`
}

type UdpSongInfo struct {
	ID         int64  `json:"id"`
	Name       string `json:"name"`
	Artist     string `json:"artist"`
	Album      string `json:"album"`
	PicUrl     string `json:"pic_url"`
	Duration   int64  `json:"duration"`
	IsFavorite bool   `json:"is_favorite"`
}

type UdpLineInfo struct {
	Text  string         `json:"text"`
	Words []UdpLyricWord `json:"words,omitempty"`
}

func (p *Player) sendRichLyricByUdp(state types.State, curLine, nextLine desktop_lyrics.LyricLine, timeMs int64) {
	curSong := p.CurSong()
	isFav := false
	if curSong.Id > 0 {
		isFav = likelist.IsLikeSong(curSong.Id)
	}
	payload := UdpLyricPayload{
		Type:    "lyric_update",
		Playing: state == types.Playing,
		TimeMs:  timeMs,
		Volume:  p.Volume(),
		Mode:    p.Mode().String(),
		Song: UdpSongInfo{
			ID:         curSong.Id,
			Name:       curSong.Name,
			Artist:     curSong.ArtistName(),
			Album:      curSong.Album.Name,
			PicUrl:     curSong.PicUrl,
			Duration:   curSong.Duration.Milliseconds(),
			IsFavorite: isFav,
		},
		CurrentLine: UdpLineInfo{Text: curLine.Text},
		NextLine:    UdpLineInfo{Text: nextLine.Text},
	}
	for _, w := range curLine.Words {
		payload.CurrentLine.Words = append(payload.CurrentLine.Words, UdpLyricWord{
			Word:      w.Word,
			StartTime: int64(w.StartTime),
			Duration:  int64(w.EndTime - w.StartTime),
		})
	}
	data, err := json.Marshal(payload)
	if err != nil {
		return
	}
	_, _ = p.lyricConn.Write(data)
}

type UdpCommand struct {
	Command string `json:"command"`
	Value   int64  `json:"value"`
}

func startUdpCommandListener(ctx context.Context, p *Player) {
	addr, err := net.ResolveUDPAddr("udp", "127.0.0.1:16502")
	if err != nil {
		return
	}
	conn, err := net.ListenUDP("udp", addr)
	if err != nil {
		return
	}
	defer conn.Close()
	defer context.AfterFunc(ctx, func() { conn.Close() })()

	buf := make([]byte, 1024)
	for {
		n, _, err := conn.ReadFromUDP(buf)
		if err != nil {
			return
		}
		var cmd UdpCommand
		if err := json.Unmarshal(buf[:n], &cmd); err != nil {
			continue
		}
		switch cmd.Command {
		case "toggle":
			p.CtrlToggle()
		case "next":
			p.CtrlNext()
		case "previous":
			p.CtrlPrevious()
		case "like":
			isFav := false
			if curSong := p.CurSong(); curSong.Id > 0 {
				isFav = likelist.IsLikeSong(curSong.Id)
			}
			if isFav {
				p.CtrlDislikeNowPlaying()
			} else {
				p.CtrlLikeNowPlaying()
			}
		case "volume":
			p.CtrlSetVolume(int(cmd.Value))
		case "seek":
			p.CtrlSeek(time.Duration(cmd.Value) * time.Millisecond)
		}
	}
}
