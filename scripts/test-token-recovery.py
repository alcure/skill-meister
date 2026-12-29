"""Browser smoke test with a disposable server, token and offline authenticator.

Run with uv run --no-project --with selenium --with pyotp --with pillow --with zxing-cpp python scripts/test-token-recovery.py
Requires Chromium and chromedriver. No credentials, screenshots or profiles persist.
"""

import base64
import io
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time

from PIL import Image
import pyotp
from selenium import webdriver
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.chrome.service import Service
from selenium.webdriver.support.ui import WebDriverWait
from selenium.webdriver.support import expected_conditions as conditions
import zxingcpp


def run(home):
    env = dict(os.environ, HOME=str(home), SKILL_MEISTER_CONFIG=str(home / "config.toml"))
    binary = Path("target/release/skill-meister").resolve()
    old = subprocess.check_output(
        [binary, "token", "create", "harness", "--role", "admin"], env=env, text=True
    ).strip()
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        addr = "127.0.0.1:%d" % sock.getsockname()[1]
    base = "http://" + addr
    options = webdriver.ChromeOptions()
    options.binary_location = shutil.which("chromium")
    for option in ("--headless", "--disable-background-networking", "--disable-sync",
                   "--window-size=390,850", "--user-data-dir=" + str(home / "profile")):
        options.add_argument(option)
    options.add_experimental_option("prefs", {"credentials_enable_service": False,
                                               "profile.password_manager_enabled": False})
    server = subprocess.Popen([binary, "serve", "--bind", addr], env=env)
    try:
        with webdriver.Chrome(service=Service(shutil.which("chromedriver")), options=options) as driver:
            driver.implicitly_wait(4)
            def select(selector):
                return driver.find_element("css selector", selector)

            def submit():
                button = select("button[type=submit]")
                button.send_keys(Keys.ENTER)
                WebDriverWait(driver, 5).until(conditions.staleness_of(button))

            def login(token):
                driver.get(base + "/login")
                select("#token").send_keys(token)
                assert select("#token").get_attribute("value") == token
                submit()

            driver.get(base + "/login")
            for language in ("en", "pt-BR"):
                driver.add_cookie({"name": "sm_lang", "value": language, "path": "/"})
                driver.get(base + "/recover")
                assert select("html").get_attribute("lang") == language
                assert select("#code").is_displayed()
            login(old)
            driver.get(base + "/machines")
            select('a[href="/machines/recovery"]').send_keys(Keys.ENTER)
            select("#token").send_keys(old)
            submit()
            key = select("#recovery-value").text
            png = select('img[alt="QR TOTP"]').get_attribute("src").split(",", 1)[1]
            qr = zxingcpp.read_barcode(Image.open(io.BytesIO(base64.b64decode(png))))
            otp = pyotp.parse_uri(qr.text)
            assert otp.issuer == "Skill Meister"
            assert otp.secret == select("details code").get_attribute("textContent")
            assert driver.execute_script("return document.documentElement.scrollWidth <= innerWidth")
            select("#key").send_keys(key)
            code = otp.now()
            select("#code").send_keys(code)
            submit()
            select('a[href="/machines"]')
            driver.get(base + "/login")
            select('a[href="/recover"]').send_keys(Keys.ENTER)
            select("#key").send_keys(key)
            # The enrollment code has been consumed. Use the next time step.
            while otp.now() == code:
                time.sleep(0.25)
            select("#code").send_keys(otp.now())
            submit()
            replacement = select("#recovery-value").text
            assert replacement != old
            driver.get(base + "/machines")
            assert driver.current_url.endswith("/login")
            login(old)
            assert driver.current_url.endswith("/login")
            login(replacement)
            assert driver.current_url == base + "/"
            print("PASS: mobile layout, QR, enrollment, recovery, session expiry and new login")
    finally:
        server.terminate()
        server.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory))
