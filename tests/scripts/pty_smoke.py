#!/usr/bin/env python3
"""Real Unix PTY acceptance. Run after cargo build; no third-party Python packages."""
import argparse, atexit, codecs, fcntl, json, os, pathlib, pty, re, select, signal, sqlite3, subprocess, struct, tempfile, termios, time, unicodedata
class Screen:
    def __init__(self,w=80,h=24): self.w=w;self.h=h;self.x=self.y=0;self.cells=[[' ']*w for _ in range(h)];self.pending='';self.decoder=codecs.getincrementaldecoder('utf8')('replace')
    def resize(self,w,h): self.__init__(w,h)
    def feed(self,data):
        s=self.pending+self.decoder.decode(data);self.pending='';i=0
        while i<len(s):
            c=s[i]
            if c=='\x1b':
                if i+1>=len(s):self.pending=s[i:];break
                if s[i+1]=='[':
                    m=re.match(r'\x1b\[([\x20-\x3f]*)([\x40-\x7e])',s[i:])
                    if not m:self.pending=s[i:];break
                    args,cmd=m.groups();self.csi(args,cmd);i+=len(m.group());continue
                if s[i+1]==']':
                    m=re.search(r'\x07|\x1b\\',s[i+2:])
                    if not m:self.pending=s[i:];break
                    i+=2+m.end();continue
                i+=2;continue
            if c=='\r':self.x=0
            elif c=='\n':self.y=min(self.h-1,self.y+1)
            elif c=='\b':self.x=max(0,self.x-1)
            elif c=='\t':self.x=min(self.w-1,(self.x//8+1)*8)
            elif ord(c)>=32:
                if unicodedata.combining(c):
                    if self.x>0:self.cells[self.y][self.x-1]+=c
                else:
                    wide=2 if unicodedata.east_asian_width(c) in 'WF' else 1
                    if self.x>=self.w:self.x=0;self.y=min(self.h-1,self.y+1)
                    self.cells[self.y][self.x]=c
                    if wide==2 and self.x+1<self.w:self.cells[self.y][self.x+1]=''
                    self.x+=wide
            i+=1
    def csi(self,args,cmd):
        raw=args.lstrip('?');nums=[int(x or 0) for x in raw.split(';')] if re.fullmatch(r'[0-9;]*',raw) else [0]
        n=nums[0] or 1
        if cmd in 'Hf':self.y=max(0,min(self.h-1,(nums[0] or 1)-1));self.x=max(0,min(self.w-1,(nums[1] if len(nums)>1 else 1)-1))
        elif cmd=='G':self.x=min(self.w-1,n-1)
        elif cmd=='d':self.y=min(self.h-1,n-1)
        elif cmd=='A':self.y=max(0,self.y-n)
        elif cmd=='B':self.y=min(self.h-1,self.y+n)
        elif cmd=='C':self.x=min(self.w-1,self.x+n)
        elif cmd=='D':self.x=max(0,self.x-n)
        elif cmd=='J':
            mode=nums[0]
            if mode in (2,3):self.cells=[[' ']*self.w for _ in range(self.h)]
            elif mode==0:
                for yy in range(self.y,self.h):
                    for xx in range(self.x if yy==self.y else 0,self.w):self.cells[yy][xx]=' '
        elif cmd=='K':
            mode=nums[0];start=0 if mode in (1,2) else self.x;end=self.w if mode in (0,2) else self.x+1
            for x in range(start,end):self.cells[self.y][x]=' '
    def text(self):return '\n'.join(''.join(row) for row in self.cells)
LIVE=[]
def cleanup():
    for h in LIVE:
        if h.exit is None:
            try:os.write(h.fd,b'\x03')
            except OSError:pass
            pidfile=h.folder/'child.pid'
            if pidfile.exists():
                try:os.kill(int(pidfile.read_text()),signal.SIGTERM)
                except OSError:pass
            until=time.monotonic()+2
            while time.monotonic()<until:
                try:
                    pid,status=os.waitpid(h.pid,os.WNOHANG)
                    if pid:h.exit=os.waitstatus_to_exitcode(status);break
                except ChildProcessError:break
                time.sleep(.05)
            if h.exit is None:
                if pidfile.exists():
                    try:os.kill(int(pidfile.read_text()),signal.SIGKILL)
                    except OSError:pass
                try:os.kill(h.pid,signal.SIGKILL);os.waitpid(h.pid,0)
                except OSError:pass
            try:os.close(h.fd)
            except OSError:pass
atexit.register(cleanup)
class Harness:
    def __init__(self,binary,folder,args=()):
        self.binary=binary;self.folder=pathlib.Path(folder);self.folder.mkdir(parents=True,exist_ok=True);self.raw=bytearray();self.screen=Screen();self.exit=None
        self.pid,self.fd=pty.fork()
        if self.pid==0:
            os.environ['TERM']='xterm-256color';os.environ.pop('TYPING_LOG',None)
            signal.signal(signal.SIGHUP,signal.SIG_IGN)
            process=subprocess.Popen([binary,'--data-dir',str(folder),*args])
            pathlib.Path(folder,'child.pid').write_text(str(process.pid))
            code=process.wait()
            pathlib.Path(folder,'child-exit.json').write_text(json.dumps({'code':code}))
            try:
                flags=termios.tcgetattr(0)[3]
                report={'flags':flags,'canonical':bool(flags&termios.ICANON),'echo':bool(flags&termios.ECHO),'isig':bool(flags&termios.ISIG)}
            except termios.error:report={'disconnected':True}
            pathlib.Path(folder,'terminal-flags.json').write_text(json.dumps(report))
            time.sleep(.3)
            os._exit(code if code>=0 else 128-code)
        LIVE.append(self);self.original=termios.tcgetattr(self.fd);self.resize(80,24);self.drain(.8)
    def resize(self,w,h):fcntl.ioctl(self.fd,termios.TIOCSWINSZ,struct.pack('HHHH',h,w,0,0));self.screen.resize(w,h);os.kill(self.pid,signal.SIGWINCH)
    def drain(self,seconds=.2):
        until=time.monotonic()+seconds
        while time.monotonic()<until:
            if select.select([self.fd],[],[],max(0,until-time.monotonic()))[0]:
                try:data=os.read(self.fd,65536)
                except OSError:break
                if not data:break
                self.raw.extend(data);self.screen.feed(data)
    def send(self,data,delay=.3):os.write(self.fd,data.encode() if isinstance(data,str) else data);self.drain(max(delay,.65) if data=='\x1b' else delay)
    def down(self,n):self.send('\x1b[B'*n)
    def assert_text(self,text,label):
        deadline=time.monotonic()+4
        view=self.screen.text()
        while text not in view and time.monotonic()<deadline:
            self.drain(.1);view=self.screen.text()
        if text not in view:self.capture('failure');raise AssertionError(f'{label}: missing {text!r}\n{view}')
        print('PASS',label)
    def capture(self,name):self.folder.joinpath(name+'.txt').write_text(self.screen.text());self.folder.joinpath(name+'.ansi').write_bytes(self.raw)
    def stop(self,expected=0):
        try:self.send('\x03',.2)
        except OSError:pass
        until=time.monotonic()+4
        while time.monotonic()<until:
            pid,status=os.waitpid(self.pid,os.WNOHANG)
            if pid:self.exit=os.waitstatus_to_exitcode(status);break
            self.drain(.1)
        if self.exit is None:os.kill(self.pid,signal.SIGKILL);os.waitpid(self.pid,0);raise AssertionError('process did not shut down')
        flags=json.loads(self.folder.joinpath('terminal-flags.json').read_text())
        assert flags['canonical'] and flags['echo'] and flags['isig'],'terminal raw mode was not restored'
        assert b'\x1b[?1049l' in self.raw,'alternate screen not restored'
        if self.exit!=expected:self.capture('unexpected-exit')
        assert self.exit==expected,(self.exit,expected)
        print('PASS terminal restoration / exit',self.exit)
        os.close(self.fd)

def direct_hangup(binary,folder):
    # Here the app itself owns the controlling session, without our wrapper.
    pathlib.Path(folder).mkdir(parents=True,exist_ok=True)
    pid,fd=pty.fork()
    if pid==0:
        os.environ['TERM']='xterm-256color'
        os.execv(binary,[binary,'--data-dir',str(folder)])
    try:
        fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack('HHHH',24,80,0,0))
        os.kill(pid,signal.SIGWINCH)
        ready=bytearray();deadline=time.monotonic()+4
        while b'Typing trainer' not in ready and time.monotonic()<deadline:
            if select.select([fd],[],[],.1)[0]:ready.extend(os.read(fd,65536))
        assert b'Typing trainer' in ready,'direct PTY did not start'
        os.write(fd,b'\x1b[');os.close(fd);fd=None
        deadline=time.monotonic()+4
        while time.monotonic()<deadline:
            ended,status=os.waitpid(pid,os.WNOHANG)
            if ended:
                code=os.waitstatus_to_exitcode(status);pid=None
                assert code in (0,1),('direct hangup exit',code)
                print('PASS direct session master-close / bounded exit',code)
                return
            time.sleep(.05)
        raise AssertionError('direct PTY hangup left app blocked')
    finally:
        if fd is not None:os.close(fd)
        if pid is not None:
            os.kill(pid,signal.SIGKILL);os.waitpid(pid,0)

def smoke(binary,folder):
    h=Harness(binary,folder,('--duration','1','--words','1'))
    h.assert_text('Typing trainer','home');h.down(6);h.send('\r');h.assert_text('Settings','settings')
    # Editing persisted fractional offset; toggle all appearance options through real UI.
    h.down(8);h.send('\r');h.send('\x7f'*4+'37.5\r');h.assert_text('37.5','fractional offset editor')
    h.send('\x1b[B\x1b[C');h.send('\x1b[B\x1b[C');h.send('\x1b[B\x1b[C')
    for _ in range(6):h.send('\x1b[B\x1b[C')
    h.send('\x1b[A'*3+'\x1b[C');h.capture('settings');h.send('\x1b');h.down(7);h.send('\r');h.assert_text('Profiles','profiles');h.send('n');h.send('Smoke\r',.4);h.assert_text('Smoke','create profile');h.down(1);h.send('\r',.4);h.assert_text('Smoke','select profile');h.send('\x1b[A\r',.4);h.assert_text('Default','switch back profile')
    # Back to home, edit custom text and start with reliable F2 (Ctrl-Enter differs among terminals).
    h.send('\x1b');h.down(3);h.send('\r');h.assert_text('Custom text','custom editor');h.send('\x1b[200~cat\x1b[201~');h.assert_text('cat','bracketed paste editor');h.send('\x1bOQ');h.assert_text('cat','custom training target');h.send('q',.2);h.assert_text('Errors','q is training text, not quit');h.send('\x7f');h.send('cat ',.4);h.assert_text('Result','completed result');h.capture('results')
    h.send('\x1b');h.down(4);h.send('\r',.4);h.assert_text('History','history');h.assert_text('WPM','persisted history');h.send('f',.4);h.assert_text('en','history filter');h.send('e',.4);assert pathlib.Path(folder,'typing-export.json').exists();print('PASS UI export')
    h.send('\x1b');h.down(1);h.send('\r');h.assert_text('Lessons','lessons');h.send('\r');h.assert_text('Exercises','lesson exercises');h.send('\r');h.assert_text('Type to start','lesson training');h.send('\x1b');h.down(2);h.send('\r');h.assert_text('How adaptive','adaptive onboarding');h.send('\r');h.assert_text('Confidence','adaptive explanation');h.send('\r');h.assert_text('Type to start','adaptive training')
    h.send('\x1b[200~paste\x1b[201~');h.resize(50,16);h.drain(.3);h.capture('adaptive-small');h.send('\x1b');h.send('\r');h.send('\r');h.send('a');h.drain(1.4);h.assert_text('Result','timer completes without further input')
    h.send('\x1b');h.down(6);h.send('\r');h.down(14);h.send('\x1b[C');h.stop()
    con=sqlite3.connect(pathlib.Path(folder,'typing.db'));profiles=con.execute('SELECT name,config FROM profiles').fetchall();settings=json.loads(dict(profiles)['Default']);assert settings['tape_offset']==37.5;assert settings['cursor']=='underline';assert settings['animation']=='slow';assert settings['theme']=='light';assert all(settings[k] for k in ('invert','monochrome','focus','separate_input','hide_extras','high_contrast'));print('PASS persisted all appearance settings')
    rows=[json.loads(row[0]) for row in con.execute('SELECT result FROM sessions')];assert any(r['metrics']['attempts']==5 and r['metrics']['accuracy']<100 for r in rows),'correction must remember wrong q attempt';assert any('paste_rejected' in r['integrity_flags'] for r in rows),'paste integrity flag';assert any(r['metrics']['elapsed_us']==1000000 for r in rows),'timed result exactly1s';con.close()
    print('PASS metrics, paste integrity, timer exact deadline')
    # New process verifies persistent settings and raw cleanup on panic.
    panic=Harness(binary,str(pathlib.Path(folder,'panic')),('--panic-after-frames','1'))
    panic.stop(expected=101)
    term=Harness(binary,str(pathlib.Path(folder,'termination')))
    term.send('\x1b[');os.kill(int(term.folder.joinpath('child.pid').read_text()),signal.SIGTERM);term.stop();print('PASS SIGTERM while input parser waits')
    diag=Harness(binary,str(pathlib.Path(folder,'diagnostic-term')),('input-diagnostic',))
    diag.send('\x1a',.7)
    flags=termios.tcgetattr(diag.fd)[3];assert flags&termios.ICANON and flags&termios.ECHO and flags&termios.ISIG
    os.kill(int(diag.folder.joinpath('child.pid').read_text()),signal.SIGCONT);diag.assert_text('resumed','diagnostic suspend / resume')
    diag.send('\x1b[');os.kill(int(diag.folder.joinpath('child.pid').read_text()),signal.SIGTERM);diag.stop();print('PASS diagnostic SIGTERM restoration')
    suspended=Harness(binary,str(pathlib.Path(folder,'suspend')))
    suspended.send('\x1a',.7)
    flags=termios.tcgetattr(suspended.fd)[3];assert flags&termios.ICANON and flags&termios.ECHO and flags&termios.ISIG,'suspend must restore terminal'
    os.kill(int(suspended.folder.joinpath('child.pid').read_text()),signal.SIGCONT);suspended.drain(.6);suspended.assert_text('Typing trainer','resume redraw');suspended.stop();print('PASS Ctrl-Z suspend / SIGCONT')
    hang=Harness(binary,str(pathlib.Path(folder,'hangup')))
    hang.send('\x1b[')
    # Darwin does not send HUP to a subprocess while our session-leader wrapper
    # survives. Model the terminal emulator's hangup explicitly before closing.
    os.kill(int(hang.folder.joinpath('child.pid').read_text()),signal.SIGHUP)
    os.close(hang.fd);until=time.monotonic()+4
    while not hang.folder.joinpath('child-exit.json').exists() and time.monotonic()<until:time.sleep(.05)
    assert hang.folder.joinpath('child-exit.json').exists(),'terminal hangup left application blocked'
    code=json.loads(hang.folder.joinpath('child-exit.json').read_text())['code'];assert code in (0,1),code
    _,status=os.waitpid(hang.pid,0);hang.exit=os.waitstatus_to_exitcode(status);print('PASS terminal hangup bounded exit')
    direct_hangup(binary,str(pathlib.Path(folder,'direct-hangup')))
    print('PASS all PTY scenarios; captures',folder)
if __name__=='__main__':
    ap=argparse.ArgumentParser();ap.add_argument('--binary',default='target/debug/typing');ap.add_argument('--output');a=ap.parse_args();binary=str(pathlib.Path(a.binary).resolve());folder=a.output or tempfile.mkdtemp(prefix='typing-pty-');pathlib.Path(folder).mkdir(parents=True,exist_ok=True);smoke(binary,folder)
