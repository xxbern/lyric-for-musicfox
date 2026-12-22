package ui

import (
	"context"
	"encoding/json"
	"errors"
	"net"
	"time"

	"github.com/go-musicfox/go-musicfox/internal/desktop_lyrics"
	"github.com/go-musicfox/go-musicfox/internal/netease"
	"github.com/go-musicfox/go-musicfox/internal/structs"
	"github.com/go-musicfox/go-musicfox/internal/types"
	"github.com/go-musicfox/go-musicfox/utils/likelist"
	code "github.com/go-musicfox/go-musicfox/utils/struct"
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
	Source  int64
	Offset  int
	Index   int
	Song    int64
	Version uint64
	Command string `json:"command"`
	Value   int64  `json:"value"`
}

func startUdpCommandListener(ctx context.Context, p *Player) {
	addr, err := net.ResolveUDPAddr("udp4", "127.0.0.1:16502")
	if err != nil {
		return
	}
	conn, err := net.ListenUDP("udp4", addr)
	if err != nil {
		return
	}
	listenCommands(ctx, p, conn)
}

func listenCommands(ctx context.Context, p *Player, conn *net.UDPConn) {
	defer conn.Close()
	defer context.AfterFunc(ctx, func() { conn.Close() })()

	buf := make([]byte, 1024)
	// A slow network request must never stall browsing or selecting the live queue.
	local := make(chan listRequest, 4)
	go serveLists(ctx, p, conn, local)
	requests := make(chan listRequest, 4)
	go serveLists(ctx, p, conn, requests)
	for {
		n, from, err := conn.ReadFromUDP(buf)
		if err != nil {
			if ctx.Err() != nil || errors.Is(err, net.ErrClosed) {
				return
			}
			time.Sleep(20 * time.Millisecond)
			continue
		}
		var cmd UdpCommand
		if err := json.Unmarshal(buf[:n], &cmd); err != nil {
			continue
		}
		switch cmd.Command {
		case "browse", "select":
			dest := requests
			if cmd.Source == 0 {
				dest = local
			}
			select {
			case dest <- listRequest{cmd, from}:
			default:
				writePage(conn, from, listPage{Items: []listItem{}, Error: "播放器忙，请稍后重试"})
			}
		case "refresh":
			p.updateDesktopLyrics()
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

// Source 0 is the live queue, -1 is the user's playlists, positive IDs
// address a cached playlist. Browsing never changes the running queue.
type listRequest struct {
	UdpCommand
	from *net.UDPAddr
}
type listItem struct {
	ID            int64
	Title, Artist string
}
type listPage struct {
	Items           []listItem
	Offset, Current int
	More            bool
	Version         uint64
	Error           string
}

func (p *Player) queuePage(cmd UdpCommand, songs []structs.Song) listPage {
	page := listPage{Current: -1, Items: []listItem{}}
	if cmd.Source == 0 {
		page.Current = p.CurSongIndex()
	}
	page.Offset = max(0, cmd.Offset)
	if cmd.Offset < 0 && page.Current >= 0 {
		page.Offset = page.Current / 5 * 5
	}
	for i, s := range songs {
		page.Version = page.Version*31 + uint64(s.Id)
		if i >= page.Offset && i-page.Offset < 5 {
			page.Items = append(page.Items, listItem{s.Id, s.Name, s.ArtistName()})
		}
	}
	page.More = len(songs)-page.Offset > 5
	return page
}

func serveLists(ctx context.Context, p *Player, conn *net.UDPConn, requests <-chan listRequest) {
	var source, owner int64
	var cache []structs.Song
	query := func(cmd UdpCommand) listPage {
		fail := func(msg string) listPage { return listPage{Error: msg, Current: -1, Items: []listItem{}} }
		if cmd.Offset > 1000000 || cmd.Source < -1 {
			return fail("无效页码")
		}
		if cmd.Source != 0 {
			user := p.netease.user
			if code.CheckUserInfo(user) == code.NeedLogin {
				return fail("请先在 MusicFox 登录")
			}
			uid := user.UserId
			if cmd.Source == -1 {
				off := max(cmd.Offset, 0)
				status, lists, more := netease.FetchUserPlaylists(uid, 5, off)
				if status != code.Success {
					return fail("歌单加载失败")
				}
				page := listPage{Current: -1, Items: []listItem{}, Offset: off, More: more}
				for _, l := range lists {
					page.Items = append(page.Items, listItem{l.Id, l.Name, l.Creator.Nickname})
				}
				return page
			}
			if owner != uid || source != cmd.Source || (cmd.Offset < 0 && cmd.Command == "browse") {
				status, songs := netease.FetchSongsOfPlaylist(cmd.Source, true)
				if status != code.Success {
					return fail("歌曲加载失败")
				}
				source, owner, cache = cmd.Source, uid, songs
			}
		}
		songs := cache
		if cmd.Source == 0 {
			songs = p.Playlist()
		}
		page := p.queuePage(cmd, songs)
		if cmd.Command == "browse" {
			return page
		}
		if cmd.Index < 0 || cmd.Index >= len(songs) || songs[cmd.Index].Id != cmd.Song || page.Version != cmd.Version {
			return fail("列表已更新，请重新打开")
		}
		// Run mutations via the existing player control loop.
		done := make(chan bool, 1)
		deadline := time.Now().Add(3 * time.Second)
		signal := CtrlSignal{Type: "UDPSelect", udpSelect: func() {
			if time.Now().After(deadline) || ctx.Err() != nil {
				done <- false
				return
			}
			if cmd.Source == 0 {
				current := p.Playlist()
				if cmd.Index >= len(current) || current[cmd.Index].Id != cmd.Song || p.queuePage(cmd, current).Version != cmd.Version {
					done <- false
					return
				}
				songs = current
			} else {
				p.playingMenu = nil
				p.playingMenuKey = CurPlaylistKey
				p.playlistUpdateAt = time.Now()
			}
			p.InitSongManager(cmd.Index, songs)
			done <- true
			p.StartPlay()
		}}
		select {
		case p.ctrl <- signal:
		case <-ctx.Done():
			return fail("播放器已关闭")
		case <-time.After(time.Until(deadline)):
			return fail("播放器忙，请稍后重试")
		}
		select {
		case ok := <-done:
			if !ok {
				return fail("列表已更新，请重新打开")
			}
		case <-time.After(time.Until(deadline)):
			return fail("播放器未响应")
		}
		return p.queuePage(UdpCommand{Offset: -1}, songs)
	}
	for {
		select {
		case <-ctx.Done():
			return
		case req := <-requests:
			writePage(conn, req.from, query(req.UdpCommand))
		}
	}
}

func writePage(conn *net.UDPConn, to *net.UDPAddr, page listPage) {
	data, err := json.Marshal(page)
	if err != nil || len(data) >= 60000 {
		data, _ = json.Marshal(listPage{Items: []listItem{}, Error: "列表数据过长"})
	}
	_, _ = conn.WriteToUDP(data, to)
}
