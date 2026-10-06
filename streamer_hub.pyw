import sys
import os
import json
import socketio
from PySide6.QtWidgets import (
    QApplication, QMainWindow, QWidget, QVBoxLayout, QHBoxLayout,
    QLabel, QLineEdit, QPushButton, QStackedWidget, QFrame,
    QGridLayout, QCheckBox, QListWidget, QListWidgetItem, QSlider,
    QSizePolicy
)
from PySide6.QtCore import Qt, QTimer, QProcess, Signal, QObject, QThread
from PySide6.QtGui import QFont
from PySide6.QtWebEngineWidgets import QWebEngineView

# --- RUTAS AL PROYECTO BACKEND ---
BASE_DIR = os.path.dirname(os.path.abspath(__file__))
MULTICHAT_DIR = os.path.join(BASE_DIR, "backend")
CONFIG_PATH = os.path.join(MULTICHAT_DIR, "config.json")
NODE_SCRIPT = os.path.join(MULTICHAT_DIR, "server.js")

# --- SOCKET.IO SIGNALS ---
class SocketSignals(QObject):
    status_updated = Signal(dict)
    chat_received = Signal(dict)

sio_signals = SocketSignals()
sio = socketio.Client()

@sio.on('platform_status')
def on_platform_status(data):
    sio_signals.status_updated.emit(data)

@sio.on('chat_message')
def on_chat_message(data):
    sio_signals.chat_received.emit(data)

def get_stylesheet(is_dark=False):
    if is_dark:
        bg_main = "#2a2734"
        bg_sidebar = "#1e1c26"
        bg_window = "#312e3d"
        text_color = "#e0e0e0"
        text_dim = "#aaaaaa"
        border = "#111111"
        btn_base = "#454157"
        btn_hover = "#57526b"
        btn_active = "#c46c24"
        c_orange = "#b45c14"
        c_red = "#982c1c"
        c_blue = "#3c6494"
        c_pink = "#885070"
    else:
        bg_main = "#d8a0c0"
        bg_sidebar = "#f8e4c8"
        bg_window = "#f8e4c8"
        text_color = "#2a2a2a"
        text_dim = "#666666"
        border = "#2a2a2a"
        btn_base = "#f8e4c8"
        btn_hover = "#fcdab4"
        btn_active = "#f4b46c"
        c_orange = "#f48c44"
        c_red = "#e84c3c"
        c_blue = "#7cb4f4"
        c_pink = "#d8a0c0"

    return f"""
    QWidget {{
        font-family: "Comic Sans MS", "Comic Neue", cursive, sans-serif;
        font-size: 14px;
        color: {text_color};
    }}
    QMainWindow {{ background-color: {bg_main}; }}
    #sidebar {{ background-color: {bg_sidebar}; border-right: 2px solid {border}; }}
    #profileName {{ font-size: 16px; font-weight: bold; color: {text_color}; }}
    #profileHandle {{ color: {text_dim}; font-size: 12px; }}

    QPushButton.sidebar-category {{
        background-color: transparent; color: {text_color}; text-align: left;
        padding: 8px 10px; border: none; font-weight: bold; font-size: 15px; margin-top: 5px;
    }}
    QPushButton.sidebar-category:hover {{ background-color: {btn_hover}; border: 2px solid {border}; }}

    QPushButton.sidebar-subbtn {{
        background-color: transparent; color: {text_dim}; text-align: left;
        padding: 6px 15px; border: none; font-size: 14px; margin-left: 20px; border-left: 2px solid {text_dim};
    }}
    QPushButton.sidebar-subbtn:hover {{ color: {text_color}; background-color: {btn_hover}; border-left: 2px solid {c_orange}; }}
    QPushButton.sidebar-subbtn:checked {{ color: #2a2a2a; background-color: {c_orange}; border: 2px solid {border}; font-weight: bold; }}

    QPushButton.sidebar-btn {{
        background-color: transparent; color: {text_color}; text-align: left;
        padding: 10px 15px; border: 2px solid transparent; font-weight: bold; font-size: 15px;
    }}
    QPushButton.sidebar-btn:hover {{ background-color: {btn_hover}; border: 2px solid {border}; }}
    QPushButton.sidebar-btn:checked {{ background-color: {c_orange}; color: #2a2a2a; border: 2px solid {border}; }}

    #retroWindow {{ background-color: {bg_window}; border: 2px solid {border}; margin-top: 5px; margin-bottom: 5px; }}
    #retroTitleBar {{ border-bottom: 2px solid {border}; }}
    #retroTitleBar.orange {{ background-color: {c_orange}; }}
    #retroTitleBar.red {{ background-color: {c_red}; }}
    #retroTitleBar.blue {{ background-color: {c_blue}; }}
    #retroTitleBar.pink {{ background-color: {c_pink}; }}
    #retroTitleText {{ font-size: 15px; font-weight: bold; color: #2a2a2a; }}
    #retroControlBtn {{ background-color: {bg_window}; border: 2px solid {border}; font-weight: bold; font-size: 12px; padding: 0px; color: {text_color}; }}
    #retroControlBtn:hover {{ background-color: {c_red}; color: #fff; }}
    #retroContent {{ background-color: transparent; }}

    QLineEdit {{ background-color: {"#222" if is_dark else "#fff"}; color: {"#fff" if is_dark else "#000"}; border: 2px solid {border}; padding: 8px; font-size: 14px; }}
    QLineEdit:focus {{ background-color: {"#333" if is_dark else "#fffde7"}; }}
    QPushButton.primary-btn {{ background-color: {c_orange}; color: #2a2a2a; border: 2px solid {border}; padding: 8px 16px; font-weight: bold; font-size: 14px; }}
    QPushButton.primary-btn:hover {{ background-color: {btn_hover}; }}
    QPushButton.primary-btn:pressed {{ background-color: {btn_active}; padding: 10px 14px 6px 18px; }}

    QListWidget {{ background-color: {"#222" if is_dark else "#fff"}; border: 2px solid {border}; outline: none; }}
    QListWidget::item {{ border-bottom: 1px solid {border}; padding: 8px; }}
    QListWidget::item:selected {{ background-color: {c_orange}; color: #2a2a2a; }}
    
    #chatViewer {{ background-color: {"#111" if is_dark else "#fdf5e6"}; border: 3px solid {border}; font-size: 16px; }}
    #chatViewer::item {{ border-bottom: 1px dashed {text_dim}; padding: 10px; }}
    
    QCheckBox::indicator {{ width: 18px; height: 18px; border: 2px solid {border}; background: {"#222" if is_dark else "#fff"}; }}
    QCheckBox::indicator:checked {{ background: {c_orange}; }}
    """

def create_retro_window(title_text, content_layout, color_class="orange"):
    window = QFrame()
    window.setObjectName("retroWindow")
    window.setSizePolicy(QSizePolicy.Preferred, QSizePolicy.Maximum)
    main_layout = QVBoxLayout(window)
    main_layout.setContentsMargins(0, 0, 0, 0)
    main_layout.setSpacing(0)
    
    title_bar = QFrame()
    title_bar.setObjectName("retroTitleBar")
    title_bar.setProperty("class", color_class)
    title_layout = QHBoxLayout(title_bar)
    title_layout.setContentsMargins(10, 6, 10, 6)
    
    lbl_title = QLabel(title_text)
    lbl_title.setObjectName("retroTitleText")
    
    controls = QFrame()
    controls_layout = QHBoxLayout(controls)
    controls_layout.setContentsMargins(0, 0, 0, 0)
    controls_layout.setSpacing(4)
    btn_min = QPushButton("-")
    btn_min.setObjectName("retroControlBtn")
    btn_min.setFixedSize(22, 22)
    btn_close = QPushButton("X")
    btn_close.setObjectName("retroControlBtn")
    btn_close.setFixedSize(22, 22)
    controls_layout.addWidget(btn_min)
    controls_layout.addWidget(btn_close)
    
    title_layout.addWidget(lbl_title)
    title_layout.addStretch()
    title_layout.addWidget(controls)
    
    main_layout.addWidget(title_bar)
    
    content_area = QWidget()
    content_area.setObjectName("retroContent")
    wrapper_layout = QVBoxLayout(content_area)
    wrapper_layout.setContentsMargins(15, 15, 15, 15)
    
    if isinstance(content_layout, QWidget):
        wrapper_layout.addWidget(content_layout)
    else:
        wrapper_layout.addLayout(content_layout)
    main_layout.addWidget(content_area)
    return window


class KickFetchThread(QThread):
    finished = Signal(dict)
    error = Signal(str)

    def __init__(self, username):
        super().__init__()
        self.username = username

    def run(self):
        import urllib.request
        import json
        try:
            req = urllib.request.Request(
                f'https://kick.com/api/v1/channels/{self.username}',
                headers={'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)'}
            )
            with urllib.request.urlopen(req) as response:
                data = json.loads(response.read().decode('utf-8'))
                
            user_data = data.get('user', {})
            profile_url = user_data.get('profile_pic')
            
            img_data = b""
            if profile_url:
                req_img = urllib.request.Request(profile_url, headers={'User-Agent': 'Mozilla/5.0'})
                with urllib.request.urlopen(req_img) as response_img:
                    img_data = response_img.read()
                    
            self.finished.emit({
                'username': user_data.get('username', self.username),
                'image_bytes': img_data
            })
        except Exception as e:
            self.error.emit(str(e))


class StreamerHub(QMainWindow):
    def __init__(self):
        super().__init__()
        self.is_dark_mode = False
        self.setWindowTitle("MultiChat de Uplifto")
        self.resize(1200, 800)
        
        self.central_widget = QWidget()
        self.setCentralWidget(self.central_widget)
        self.main_layout = QHBoxLayout(self.central_widget)
        self.main_layout.setContentsMargins(0, 0, 0, 0)
        self.main_layout.setSpacing(0)
        
        self.stacked_widget = QStackedWidget()
        self.nav_buttons = []
        
        # --- Lógica MultiChat ---
        self.node_process = QProcess(self)
        self.node_process.setWorkingDirectory(MULTICHAT_DIR)
        
        # UI Elements for Multichat status
        self.mc_status_labels = {}
        self.mc_inputs = {}
        
        # Conectar señales de Socket.IO
        sio_signals.status_updated.connect(self.update_multichat_status)
        
        self.videoshare_queue = []
        sio_signals.chat_received.connect(self.process_videoshare_chat)
        
        self.setup_sidebar()
        
        main_area = QWidget()
        main_area_layout = QVBoxLayout(main_area)
        main_area_layout.setContentsMargins(30, 30, 30, 30)
        main_area_layout.addWidget(self.stacked_widget)
        self.main_layout.addWidget(main_area)
        
        self.apply_theme()
        self.btn_home.setChecked(True)
        self.switch_page(0, self.btn_home)
        
        self.load_multichat_config()

    def closeEvent(self, event):
        if self.node_process.state() == QProcess.Running:
            self.node_process.terminate()
            self.node_process.waitForFinished(1000)
        if sio.connected:
            sio.disconnect()
        event.accept()

    def apply_theme(self):
        self.setStyleSheet(get_stylesheet(self.is_dark_mode))
        self.style().unpolish(self)
        self.style().polish(self)

    def toggle_theme(self):
        self.is_dark_mode = not self.is_dark_mode
        self.apply_theme()

    def setup_sidebar(self):
        self.sidebar = QFrame()
        self.sidebar.setObjectName("sidebar")
        self.sidebar.setFixedWidth(240)
        
        self.sidebar_layout = QVBoxLayout(self.sidebar)
        self.sidebar_layout.setContentsMargins(15, 30, 15, 30)
        self.sidebar_layout.setSpacing(0)
        
        profile_widget = QWidget()
        profile_layout = QHBoxLayout(profile_widget)
        profile_layout.setContentsMargins(5, 0, 5, 0)
        
        self.lbl_avatar = QLabel()
        self.lbl_avatar.setFixedSize(40, 40)
        self.lbl_avatar.setStyleSheet("background-color: #d8a0c0; border: 2px solid #2a2a2a; border-radius: 20px;")
        
        names_layout = QVBoxLayout()
        self.lbl_name = QLabel("No Configurado")
        self.lbl_name.setObjectName("profileName")
        self.lbl_handle = QLabel("@usuario")
        self.lbl_handle.setObjectName("profileHandle")
        names_layout.addWidget(self.lbl_name)
        names_layout.addWidget(self.lbl_handle)
        
        profile_layout.addWidget(self.lbl_avatar)
        profile_layout.addLayout(names_layout)
        profile_layout.addStretch()
        
        self.sidebar_layout.addWidget(profile_widget)
        self.sidebar_layout.addSpacing(30)
        
        self.btn_home = QPushButton("🏠 Home")
        self.btn_home.setProperty("class", "sidebar-btn")
        self.btn_home.setCheckable(True)
        self.btn_home.clicked.connect(lambda _, i=0, b=self.btn_home: self.switch_page(i, b))
        self.sidebar_layout.addWidget(self.btn_home)
        self.nav_buttons.append(self.btn_home)
        
        page_idx = 0
        self.stacked_widget.addWidget(self.create_home_page())
        
        def add_category(icon, name, subpages):
            nonlocal page_idx
            btn_cat = QPushButton(f"{icon} {name}")
            btn_cat.setProperty("class", "sidebar-category")
            self.sidebar_layout.addWidget(btn_cat)
            
            sub_container = QWidget()
            sub_layout = QVBoxLayout(sub_container)
            sub_layout.setContentsMargins(0, 0, 0, 0)
            sub_layout.setSpacing(0)
            
            btn_cat.clicked.connect(lambda _, c=sub_container: c.setVisible(not c.isVisible()))
            
            for sub_name, widget_builder in subpages:
                page_idx += 1
                self.stacked_widget.addWidget(widget_builder())
                btn_sub = QPushButton(sub_name)
                btn_sub.setProperty("class", "sidebar-subbtn")
                btn_sub.setCheckable(True)
                btn_sub.clicked.connect(lambda _, i=page_idx, b=btn_sub: self.switch_page(i, b))
                sub_layout.addWidget(btn_sub)
                self.nav_buttons.append(btn_sub)
                
            self.sidebar_layout.addWidget(sub_container)
            sub_container.setVisible(False)

        add_category("💬", "MultiChat", [
            ("Info / Qué es", self.create_multichat_info),
            ("Dashboard", self.create_multichat_dash),
            ("Chat en Vivo", self.create_multichat_viewer)
        ])
        
        add_category("📺", "VideoShare", [
            ("Info / Qué es", self.create_videoshare_info),
            ("Dashboard", self.create_videoshare_dash),
            ("Reproductor", self.create_videoshare_viewer)
        ])
        
        add_category("🗣️", "Text-to-Speech", [
            ("Info / Qué es", self.create_tts_info),
            ("Dashboard", self.create_tts_dash),
            ("Logs en vivo", self.create_tts_viewer)
        ])

        self.sidebar_layout.addSpacing(20)
        
        page_idx += 1
        self.btn_settings = QPushButton("⚙️ Settings")
        self.btn_settings.setProperty("class", "sidebar-btn")
        self.btn_settings.setCheckable(True)
        self.btn_settings.clicked.connect(lambda _, i=page_idx, b=self.btn_settings: self.switch_page(i, b))
        self.sidebar_layout.addWidget(self.btn_settings)
        self.nav_buttons.append(self.btn_settings)
        self.stacked_widget.addWidget(self.create_settings_page())
        
        self.sidebar_layout.addStretch()
        
        btn_theme = QPushButton("🌓 Toggle Dark Mode")
        btn_theme.setProperty("class", "primary-btn")
        btn_theme.clicked.connect(self.toggle_theme)
        self.sidebar_layout.addWidget(btn_theme)
        
        self.main_layout.addWidget(self.sidebar)

    def switch_page(self, index, active_btn):
        self.stacked_widget.setCurrentIndex(index)
        for btn in self.nav_buttons:
            btn.setChecked(False)
        active_btn.setChecked(True)

    def create_page_wrapper(self, title, description=None, align_top=True):
        page = QWidget()
        layout = QVBoxLayout(page)
        if align_top:
            layout.setAlignment(Qt.AlignTop)
        
        lbl_title = QLabel(title)
        lbl_title.setStyleSheet("font-size: 28px; font-weight: bold; margin-bottom: 5px;")
        layout.addWidget(lbl_title)
        
        if description:
            lbl_desc = QLabel(description)
            lbl_desc.setStyleSheet("font-size: 15px; margin-bottom: 15px;")
            layout.addWidget(lbl_desc)
            
        return page, layout

    def create_home_page(self):
        page = QWidget()
        layout = QVBoxLayout(page)
        layout.setAlignment(Qt.AlignTop | Qt.AlignHCenter)
        layout.addSpacing(50)
        lbl_title = QLabel("MultiChat de Uplifto")
        lbl_title.setStyleSheet("font-size: 38px; font-weight: bold; margin-bottom: 10px;")
        lbl_title.setAlignment(Qt.AlignCenter)
        layout.addWidget(lbl_title)
        lbl_subtitle = QLabel("Panel de Control y Estado de Conexiones")
        lbl_subtitle.setStyleSheet("font-size: 16px;")
        lbl_subtitle.setAlignment(Qt.AlignCenter)
        layout.addWidget(lbl_subtitle)
        return page

    # --- MULTICHAT LOGIC ---
    def load_multichat_config(self):
        try:
            with open(CONFIG_PATH, 'r', encoding='utf-8') as f:
                data = json.load(f)
                self.mc_inputs['kick'].setText(data.get("kickUsername", ""))
                self.mc_inputs['tiktok'].setText(data.get("tiktokUsername", ""))
                self.mc_inputs['twitch'].setText(data.get("twitchUsername", ""))
                self.mc_inputs['youtube'].setText(data.get("youtubeId", ""))
        except Exception as e:
            print("Error loading config:", e)

    def save_and_connect_multichat(self):
        # 1. Guardar config
        try:
            with open(CONFIG_PATH, 'r', encoding='utf-8') as f:
                data = json.load(f)
        except:
            data = {}
            
        data["kickUsername"] = self.mc_inputs['kick'].text().strip()
        data["tiktokUsername"] = self.mc_inputs['tiktok'].text().strip()
        data["twitchUsername"] = self.mc_inputs['twitch'].text().strip()
        data["youtubeId"] = self.mc_inputs['youtube'].text().strip()
        
        with open(CONFIG_PATH, 'w', encoding='utf-8') as f:
            json.dump(data, f, indent=2)
            
        # 2. Reiniciar el backend
        if self.node_process.state() == QProcess.Running:
            self.node_process.terminate()
            self.node_process.waitForFinished(2000)
            
        # Matamos al puerto si queda colgado sin abrir ventana CMD
        if os.name == 'nt':
            import subprocess
            subprocess.run(["taskkill", "/F", "/IM", "node.exe"], creationflags=subprocess.CREATE_NO_WINDOW)
            
        self.node_process.start("node", ["server.js"])
        
        # 3. Conectar al Socket.IO
        QTimer.singleShot(2000, self.connect_socketio) # Esperar a que el server levante
        
    def connect_socketio(self):
        if not sio.connected:
            try:
                sio.connect('http://localhost:3000')
            except Exception as e:
                print("Socket.IO connect error:", e)
                
        # Refrescar vista web
        if hasattr(self, 'web_chat_view'):
            self.web_chat_view.setUrl("http://localhost:3000/")

    def update_multichat_status(self, platform_status):
        # platform_status -> {"kick": true, "tiktok": false, ...}
        for plat, connected in platform_status.items():
            if plat in self.mc_status_labels:
                lbl = self.mc_status_labels[plat]
                if connected:
                    lbl.setText("Conectado")
                    lbl.setStyleSheet("background-color: #a8e6cf; padding: 4px 10px; border: 1px solid #2a2a2a; border-radius: 12px; font-size: 12px; color: black; font-weight: bold;")
                else:
                    lbl.setText("Desconectado")
                    lbl.setStyleSheet("background-color: #f8c8c8; padding: 4px 10px; border: 1px solid #2a2a2a; border-radius: 12px; font-size: 12px; color: black;")


    def create_multichat_info(self):
        page, layout = self.create_page_wrapper("💬 MultiChat: Información", "Herramienta que unifica los chats de múltiples plataformas en un solo overlay para OBS.")
        return page

    def create_multichat_dash(self):
        page, layout = self.create_page_wrapper("⚙️ Dashboard - MultiChat", "Configura tus cuentas y conecta.")
        h_layout = QHBoxLayout()
        
        col_left = QVBoxLayout()
        accounts_inner = QVBoxLayout()
        
        mapping = [
            ("Kick Username", "Farfadox", "kick", "assets/kick.ico"),
            ("TikTok Username", "sakadou", "tiktok", "assets/tiktok.ico"),
            ("Twitch Username", "Ej: elxokas", "twitch", "assets/twitch.png"),
            ("YouTube Video ID", "Ej: @PewDiePie", "youtube", "assets/youtube.ico")
        ]
        
        from PySide6.QtGui import QIcon, QPixmap
        
        for name, ph, key, icon_path in mapping:
            lbl_row = QHBoxLayout()
            icon_lbl = QLabel()
            icon_lbl.setPixmap(QPixmap(os.path.join(BASE_DIR, icon_path)).scaled(16, 16, Qt.KeepAspectRatio, Qt.SmoothTransformation))
            lbl_row.addWidget(icon_lbl)
            lbl_row.addWidget(QLabel(name))
            lbl_row.addStretch()
            accounts_inner.addLayout(lbl_row)
            
            inp = QLineEdit()
            inp.setPlaceholderText(ph)
            self.mc_inputs[key] = inp
            accounts_inner.addWidget(inp)
            accounts_inner.addSpacing(10)
            
        btn_connect = QPushButton("Guardar y Conectar")
        btn_connect.setProperty("class", "primary-btn")
        btn_connect.clicked.connect(self.save_and_connect_multichat)
        accounts_inner.addWidget(btn_connect)
        col_left.addWidget(create_retro_window("Cuentas", accounts_inner, "orange"))
        col_left.addStretch()
        
        col_right = QVBoxLayout()
        status_inner = QVBoxLayout()
        for key, plat, icon_path in [
            ("kick", "Kick", "assets/kick.ico"), 
            ("tiktok", "TikTok", "assets/tiktok.ico"), 
            ("twitch", "Twitch", "assets/twitch.png"), 
            ("youtube", "YouTube", "assets/youtube.ico")
        ]:
            row = QHBoxLayout()
            icon_lbl = QLabel()
            icon_lbl.setPixmap(QPixmap(os.path.join(BASE_DIR, icon_path)).scaled(16, 16, Qt.KeepAspectRatio, Qt.SmoothTransformation))
            row.addWidget(icon_lbl)
            row.addWidget(QLabel(plat))
            row.addStretch()
            lbl_stat = QLabel("Desconectado")
            lbl_stat.setStyleSheet("background-color: #f8c8c8; padding: 4px 10px; border: 1px solid #2a2a2a; border-radius: 12px; font-size: 12px; color: black;")
            self.mc_status_labels[key] = lbl_stat
            row.addWidget(lbl_stat)
            status_inner.addLayout(row)
        col_right.addWidget(create_retro_window("Estado en Vivo", status_inner, "red"))
        
        obs_inner = QVBoxLayout()
        obs_row = QHBoxLayout()
        inp_obs = QLineEdit("http://localhost:3000/")
        inp_obs.setReadOnly(True)
        btn_copy = QPushButton("Copiar")
        btn_copy.setProperty("class", "primary-btn")
        obs_row.addWidget(inp_obs)
        obs_row.addWidget(btn_copy)
        obs_inner.addLayout(obs_row)
        obs_help = QLabel("Añade este link como 'Fuente de Navegador' en OBS.")
        obs_inner.addWidget(obs_help)
        col_right.addWidget(create_retro_window("Link para OBS", obs_inner, "pink"))
        col_right.addStretch()
        
        h_layout.addLayout(col_left, 1)
        h_layout.addLayout(col_right, 1)
        layout.addLayout(h_layout)
        return page

    def create_multichat_viewer(self):
        page, layout = self.create_page_wrapper("📺 Chat en Vivo", align_top=False)
        
        # Popout Button Header
        h_layout = QHBoxLayout()
        btn_popout = QPushButton("🔗 Abrir Ventana Flotante")
        btn_popout.setProperty("class", "primary-btn")
        btn_popout.clicked.connect(self.open_floating_chat)
        h_layout.addStretch()
        h_layout.addWidget(btn_popout)
        layout.addLayout(h_layout)
        
        self.web_chat_view = QWebEngineView()
        self.web_chat_view.setUrl("http://localhost:3000/index.html")
        
        view_wrapper = QFrame()
        view_wrapper.setStyleSheet("border: 2px solid #2a2a2a; background: #2a2a2a;")
        vw_layout = QVBoxLayout(view_wrapper)
        vw_layout.setContentsMargins(0,0,0,0)
        vw_layout.addWidget(self.web_chat_view)
        
        layout.addWidget(view_wrapper)
        return page

    def open_floating_chat(self):
        if not hasattr(self, 'floating_chat_win') or not self.floating_chat_win.isVisible():
            self.floating_chat_win = QMainWindow(self)
            self.floating_chat_win.setWindowTitle("Chat Flotante")
            self.floating_chat_win.resize(350, 600)
            
            # Mantener siempre por encima (Always on Top)
            self.floating_chat_win.setWindowFlags(Qt.Window | Qt.WindowStaysOnTopHint)
            
            cw = QWidget()
            cl = QVBoxLayout(cw)
            cl.setContentsMargins(0,0,0,0)
            
            web_view = QWebEngineView()
            web_view.setUrl("http://localhost:3000/index.html")
            cl.addWidget(web_view)
            
            self.floating_chat_win.setCentralWidget(cw)
            self.floating_chat_win.show()

    # --- VIDEOSHARE ---
    def create_videoshare_info(self):
        page, layout = self.create_page_wrapper("📺 VideoShare: Información", "Permite a tus viewers compartir videos de YouTube o TikTok en vivo.")
        return page

    def create_videoshare_dash(self):
        page, layout = self.create_page_wrapper("⚙️ Dashboard - VideoShare")
        
        h_layout = QHBoxLayout()
        col_left = QVBoxLayout()
        
        # Configuración de Comando
        cmd_inner = QVBoxLayout()
        cmd_inner.addWidget(QLabel("Comando para pedir videos:"))
        self.input_vs_cmd = QLineEdit("!play")
        cmd_inner.addWidget(self.input_vs_cmd)
        col_left.addWidget(create_retro_window("Configuración", cmd_inner, "blue"))
        
        # Filtros (Desactivados por ahora, mock)
        filters_inner = QHBoxLayout()
        for src in ["YouTube", "TikTok"]:
            cb = QCheckBox(src)
            cb.setChecked(True)
            filters_inner.addWidget(cb)
        col_left.addWidget(create_retro_window("Plataformas Permitidas", filters_inner, "orange"))
        col_left.addStretch()
        
        # Cola de Reproducción
        col_right = QVBoxLayout()
        queue_inner = QVBoxLayout()
        
        self.list_vs_queue = QListWidget()
        queue_inner.addWidget(self.list_vs_queue)
        
        q_btns = QHBoxLayout()
        self.btn_vs_play = QPushButton("▶️ Reproducir Siguiente")
        self.btn_vs_play.clicked.connect(self.play_next_video)
        
        self.btn_vs_remove = QPushButton("🗑️ Eliminar Seleccionado")
        self.btn_vs_remove.clicked.connect(self.remove_selected_video)
        
        q_btns.addWidget(self.btn_vs_play)
        q_btns.addWidget(self.btn_vs_remove)
        queue_inner.addLayout(q_btns)
        
        col_right.addWidget(create_retro_window("Cola de Reproducción", queue_inner, "pink"))
        
        h_layout.addLayout(col_left, 1)
        h_layout.addLayout(col_right, 2)
        layout.addLayout(h_layout)
        return page

    def create_videoshare_viewer(self):
        page, layout = self.create_page_wrapper("📺 Reproductor", align_top=False)
        self.vs_web_view = QWebEngineView()
        self.vs_web_view.setUrl("about:blank")
        
        view_wrapper = QFrame()
        view_wrapper.setStyleSheet("border: 2px solid #2a2a2a; background: black;")
        vw_layout = QVBoxLayout(view_wrapper)
        vw_layout.setContentsMargins(0,0,0,0)
        vw_layout.addWidget(self.vs_web_view)
        
        layout.addWidget(view_wrapper)
        return page

    def process_videoshare_chat(self, data):
        if not hasattr(self, 'input_vs_cmd'): return
        cmd = self.input_vs_cmd.text().strip().lower()
        if not cmd:
            cmd = "!play"
            
        msg = data.get('message', '').strip()
        if msg.lower().startswith(cmd + " "):
            url = msg[len(cmd):].strip()
            self.parse_and_add_video(url, data.get('username', 'User'))

    def parse_and_add_video(self, url, username):
        import re
        yt_regex = r"(?:https?:\/\/)?(?:www\.)?(?:youtube\.com\/(?:[^\/\n\s]+\/\S+\/|(?:v|e(?:mbed)?)\/|\S*?[?&]v=)|youtu\.be\/)([a-zA-Z0-9_-]{11})"
        tt_regex = r"(?:https?:\/\/)?(?:www\.)?(?:tiktok\.com\/@[\w.-]+\/video\/|vt\.tiktok\.com\/)(\d+)"
        
        yt_match = re.search(yt_regex, url)
        tt_match = re.search(tt_regex, url)
        
        if yt_match:
            vid = yt_match.group(1)
            self.videoshare_queue.append({'type': 'youtube', 'id': vid, 'user': username})
            self.update_vs_queue_ui()
        elif tt_match:
            vid = tt_match.group(1)
            self.videoshare_queue.append({'type': 'tiktok', 'id': vid, 'user': username})
            self.update_vs_queue_ui()

    def update_vs_queue_ui(self):
        self.list_vs_queue.clear()
        for idx, v in enumerate(self.videoshare_queue):
            plat = "YT" if v['type'] == 'youtube' else "TK"
            self.list_vs_queue.addItem(f"{idx+1}. [{plat}] ID: {v['id']} (Pedidor: @{v['user']})")

    def play_next_video(self):
        if not self.videoshare_queue:
            self.vs_web_view.setUrl("about:blank")
            return
            
        v = self.videoshare_queue.pop(0)
        self.update_vs_queue_ui()
        
        if v['type'] == 'youtube':
            self.vs_web_view.setUrl(f"https://www.youtube.com/embed/{v['id']}?autoplay=1")
        elif v['type'] == 'tiktok':
            self.vs_web_view.setUrl(f"https://www.tiktok.com/embed/v2/{v['id']}")

    def remove_selected_video(self):
        row = self.list_vs_queue.currentRow()
        if row >= 0 and row < len(self.videoshare_queue):
            self.videoshare_queue.pop(row)
            self.update_vs_queue_ui()

    # --- TTS ---
    def create_tts_info(self):
        page, layout = self.create_page_wrapper("🗣️ TTS: Información", "Lee los mensajes de chat en voz alta con cola interactiva.")
        return page

    def create_tts_dash(self):
        page, layout = self.create_page_wrapper("⚙️ Dashboard - TTS")
        
        h_layout = QHBoxLayout()
        
        # Columna Izquierda: Configuración de Voces
        col_left = QVBoxLayout()
        
        voices_inner = QVBoxLayout()
        list_voices = QListWidget()
        list_voices.setFixedHeight(120)
        for v in ["Jorge (Loquendo)", "Carmen", "Esperanza", "Diego"]:
            item = QListWidgetItem(v)
            item.setFlags(item.flags() | Qt.ItemIsUserCheckable)
            item.setCheckState(Qt.Checked)
            list_voices.addItem(item)
        voices_inner.addWidget(list_voices)
        col_left.addWidget(create_retro_window("Voces Disponibles", voices_inner, "orange"))
        
        config_inner = QVBoxLayout()
        config_inner.addWidget(QLabel("Editando: Jorge (Loquendo)"))
        config_inner.addWidget(QLabel("Comando de chat:"))
        config_inner.addWidget(QLineEdit("!jorge"))
        config_inner.addWidget(QLabel("Volumen:"))
        slider = QSlider(Qt.Horizontal)
        config_inner.addWidget(slider)
        btn_test = QPushButton("Probar Voz")
        btn_test.setProperty("class", "primary-btn")
        config_inner.addWidget(btn_test)
        col_left.addWidget(create_retro_window("Configuración", config_inner, "blue"))
        col_left.addStretch()
        
        # Columna Derecha: Cola de Mensajes TTS (Queue)
        col_right = QVBoxLayout()
        queue_inner = QVBoxLayout()
        
        list_queue = QListWidget()
        list_queue.addItem("[TTS] @user1: Hola stream, qué tal el día!")
        list_queue.addItem("[TTS] @troll: aaaaaaaaaaaaaaaaaaaaaaaaaa")
        queue_inner.addWidget(list_queue)
        
        q_btns = QHBoxLayout()
        btn_q_skip = QPushButton("Omitir Actual")
        btn_q_remove = QPushButton("Eliminar Seleccionado")
        q_btns.addWidget(btn_q_skip)
        q_btns.addWidget(btn_q_remove)
        queue_inner.addLayout(q_btns)
        
        col_right.addWidget(create_retro_window("Cola de Mensajes TTS", queue_inner, "red"))
        
        h_layout.addLayout(col_left, 1)
        h_layout.addLayout(col_right, 1)
        
        layout.addLayout(h_layout)
        return page

    def create_tts_viewer(self):
        page, layout = self.create_page_wrapper("📜 Logs en vivo")
        list_log = QListWidget()
        list_log.addItem("[10:45] @user1 usó !jorge")
        list_log.addItem("[10:46] @troll usó !jorge (omitido)")
        layout.addWidget(list_log)
        return page

    def create_settings_page(self):
        page, layout = self.create_page_wrapper("⚙️ Settings Generales")
        
        settings_inner = QVBoxLayout()
        settings_inner.addWidget(QLabel("Ingresa tu Kick Username:"))
        
        row = QHBoxLayout()
        self.input_userid = QLineEdit()
        self.input_userid.setPlaceholderText("Ej: uplifto")
        self.btn_search = QPushButton("Buscar")
        self.btn_search.setProperty("class", "primary-btn")
        self.btn_search.clicked.connect(self.fetch_kick_profile)
        row.addWidget(self.input_userid)
        row.addWidget(self.btn_search)
        
        settings_inner.addLayout(row)
        
        self.lbl_status = QLabel("")
        settings_inner.addWidget(self.lbl_status)
        
        win_settings = create_retro_window("Kick Profile Config", settings_inner, "pink")
        layout.addWidget(win_settings)
        layout.addStretch()
        return page

    def fetch_kick_profile(self):
        username = self.input_userid.text().strip()
        if not username:
            self.lbl_status.setText("⚠️ Ingresa un username.")
            return
        self.lbl_status.setText(f"Buscando a '{username}' en Kick...")
        self.btn_search.setEnabled(False)
        
        self.fetch_thread = KickFetchThread(username)
        self.fetch_thread.finished.connect(self.on_profile_fetched)
        self.fetch_thread.error.connect(self.on_profile_error)
        self.fetch_thread.start()
        
    def on_profile_fetched(self, data):
        self.btn_search.setEnabled(True)
        username = data.get('username', 'Desconocido')
        img_bytes = data.get('image_bytes', b'')
        
        self.lbl_name.setText(username)
        self.lbl_handle.setText(f"@{username.lower()}")
        self.lbl_status.setText(f"✅ Perfil de '{username}' vinculado con éxito.")
        
        if img_bytes:
            from PySide6.QtGui import QPixmap
            pixmap = QPixmap()
            pixmap.loadFromData(img_bytes)
            # Redimensionar al tamaño del label manteniendo aspecto
            scaled_pixmap = pixmap.scaled(self.lbl_avatar.size(), Qt.KeepAspectRatioByExpanding, Qt.SmoothTransformation)
            self.lbl_avatar.setPixmap(scaled_pixmap)
            # Aplicar border-radius via QSS ya está configurado en el setup_sidebar (border-radius: 20px;)
        else:
            self.lbl_avatar.setPixmap(QPixmap())
            self.lbl_avatar.setText("N/A")

    def on_profile_error(self, err):
        self.btn_search.setEnabled(True)
        self.lbl_status.setText(f"❌ Error al buscar perfil: {err}")

if __name__ == "__main__":
    app = QApplication(sys.argv)
    window = StreamerHub()
    window.show()
    sys.exit(app.exec())
