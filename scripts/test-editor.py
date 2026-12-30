"""Test both scroll directions and live rendering against an isolated server.
Run with uv run --with selenium python scripts/test-editor.py after cargo build.
"""

import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time

from selenium import webdriver
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.chrome.service import Service
from selenium.webdriver.support.ui import WebDriverWait
from selenium.webdriver.support import expected_conditions as conditions


def run(home):
    env = dict(os.environ, HOME=str(home), SKILL_MEISTER_CONFIG=str(home / "config.toml"),
               SKILL_MEISTER_DATA_DIR=str(home / "data"))
    binary = Path("target/debug/skill-meister").resolve()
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
                   "--window-size=1500,900", "--user-data-dir=" + str(home / "profile")):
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

            login(old)
            driver.get(base + "/artifact/skill/skill-meister")
            editor = select("#sm-editor")
            preview = select("#sm-preview")
            wait = WebDriverWait(driver, 5)
            js = driver.execute_script
            original = editor.get_attribute("value")
            text = "---\nname: temp\n---\n" + "".join(
                f"## Seção {n}\n\n" + ("longo " * (150 if n < 12 else 3)) + "\n\n"
                for n in range(40)
            )
            js("arguments[0].value=arguments[1];arguments[0].dispatchEvent(new Event('input'))", editor, text)
            wait.until(lambda d: len(preview.find_elements("css selector", "h2")) == 40)
            assert not preview.text.startswith("name:")
            for source, target, n in [(preview, editor, 11), (editor, preview, 24)]:
                def position(box):
                    return js("""
                        const [el,n] = arguments;
                        let y;
                        if (el.tagName==='TEXTAREA') {
                          y = (3+n*4)*parseFloat(getComputedStyle(el).lineHeight)+10;
                        } else {
                          y = el.querySelectorAll('h2')[n].getBoundingClientRect().top
                             - el.getBoundingClientRect().top+el.scrollTop-el.clientTop;
                        }
                        return y-el.clientHeight/3;
                    """, box, n)
                js("arguments[0].scrollTop=arguments[1]", source, position(source))
                wait.until(lambda d: abs(target.get_property("scrollTop")-position(target))<4)
                time.sleep(0.2)
                assert abs(source.get_property("scrollTop")-position(source))<4
            editor.send_keys(Keys.CONTROL, Keys.END)
            editor.send_keys("**Live test**")
            wait.until(lambda d: "Live test" in preview.text)
            assert preview.find_element("css selector","strong").text == "Live test"
            js("arguments[0].scrollTop=0", preview)
            wait.until(lambda d: editor.get_property("scrollTop")==0)
            driver.set_window_size(720, 880)
            js("arguments[0].style.height='490px'", editor)
            time.sleep(0.2)
            js("arguments[0].scrollTop=arguments[0].scrollHeight", preview)
            wait.until(lambda d: js("return arguments[0].scrollTop+arguments[0].clientHeight>=arguments[0].scrollHeight-1", editor))
            js("arguments[0].value=arguments[1];arguments[0].dispatchEvent(new Event('input'))",
               editor, "---\nname: demo\n---\n# Ação\n\n- teste\n  - interno\n\nFim")
            wait.until(lambda d: "Fim" in preview.text)
            assert js("return Array.from(arguments[0].querySelectorAll('[data-sm-line]'),m=>m.dataset.smLine)",preview) == ["3","5","8"]
            driver.refresh()
            editor = select("#sm-editor")
            assert editor.get_property("value") == original
            updated = "---\nname: demo\nlicense: Apache-2.0\n---\n\n# Teste de gravação\n"
            js("arguments[0].value=arguments[1];arguments[0].dispatchEvent(new Event('input'))",
               editor, updated)
            count = len(driver.find_elements("css selector", ".revision-history tbody tr"))
            metadata = select(".editor-meta").get_property("textContent")
            editor.send_keys(Keys.CONTROL, "s")
            wait.until(lambda d: select("#sm-save-status").is_displayed())
            assert not select("#sm-unsaved").is_displayed()
            assert len(driver.find_elements("css selector", ".revision-history tbody tr")) == count + 1
            assert len(driver.find_elements("css selector", ".revision-history .mobile-sort")) == 1
            assert select("#sm-license").get_property("value") == "Apache-2.0"
            assert select(".editor-meta").get_property("textContent") != metadata
            driver.refresh()
            assert select("#sm-editor").get_property("value") == updated
            # Expiry must keep the current document open, including the unsaved text.
            main_tab = driver.current_window_handle
            driver.switch_to.new_window("tab")
            driver.get(base + "/")
            if select(".nav-toggle").is_displayed():
                select(".nav-toggle").click()
            select('form[action="/logout"] button').click()
            wait.until(conditions.url_to_be(base + "/login"))
            driver.close()
            driver.switch_to.window(main_tab)
            editor = select("#sm-editor")
            # Saving the file should not overwrite a property being edited separately.
            select('[data-dialog="sm-properties"]').click()
            license_field = select("#sm-license")
            license_field.clear()
            license_field.send_keys("MIT")
            license_field.send_keys(Keys.ESCAPE)
            editor.send_keys(Keys.CONTROL, Keys.END)
            editor.send_keys("!")
            draft = editor.get_property("value")
            select("#sm-save").click()
            wait.until(conditions.visibility_of_element_located(("css selector", "#sm-save-status a")))
            assert editor.get_property("value") == draft
            assert select("#sm-unsaved").is_displayed()
            select("#sm-save-status a").click()
            wait.until(conditions.number_of_windows_to_be(2))
            driver.switch_to.window(next(w for w in driver.window_handles if w != main_tab))
            login(old)
            driver.close()
            driver.switch_to.window(main_tab)
            select("#sm-save").click()
            wait.until(conditions.invisibility_of_element_located(("css selector", "#sm-unsaved")))
            assert select("#sm-license").get_property("value") == "MIT"
            driver.refresh()
            assert select("#sm-editor").get_property("value") == draft
            assert select("#sm-license").get_property("value") == "Apache-2.0"
            print("PASS: scroll sync, live Markdown, save, properties, history and retry after sign-in")
    finally:
        server.terminate()
        server.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory))
