import native from 'libwinc_ohos.so';
import { common, Want, wantConstant } from '@kit.AbilityKit';
import { fileManagerService } from '@kit.FileManagerServiceKit';
import { picker } from '@kit.CoreFileKit';
import { BusinessError, pasteboard } from '@kit.BasicServicesKit';

// The Winc editor UI is rendered by libwinc_ohos.so into this XComponent surface.
// ArkTS hosts the surface, bridges native file picker requests, and provides a hidden
// TextInput that gives HarmonyOS IME composition/commit support to Winc's text editor.
@Entry
@Component
struct Index {
  @State imeActive: boolean = false;
  @State imeX: number = 0;
  @State imeY: number = 0;
  @State imeWidth: number = 2;
  @State imeHeight: number = 18;
  @State pastePrompt: boolean = false;
  // Whether the input method is currently composing (preedit) text. Tracked from
  // PreviewText / printable key events; while composing, editing keys belong to the IME.
  private imeComposing: boolean = false;
  // Approximate number of composition units tracked locally for IMEs whose preview text is
  // not delivered through onChange (the system IME may draw composition text itself).
  private imeTrackedKeys: number = 0;
  // Whether Winc is currently drawing a preedit supplied by PreviewText.value.
  private previewShown: boolean = false;
  private imeController: TextInputController = new TextInputController();

  private openPicker(request: string): void {
    const parts = request.split('|');
    const id = Number(parts[0]);
    const mode = parts[1];
    const name = parts.length > 2 && parts[2].length > 0 ? parts[2] : 'untitled.txt';
    const filters = parts.length > 3 ? parts[3] : '';
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    const documentPicker = new picker.DocumentViewPicker(context);
    if (mode === 'save') {
      const options: picker.DocumentSaveOptions = { newFileNames: [name] };
      if (filters.length > 0) {
        const ext = name.includes('.') ? name.substring(name.lastIndexOf('.')) : '';
        if (ext.length > 1) {
          options.fileSuffixChoices = [ext];
        }
      }
      documentPicker.save(options).then((uris: string[]): void => {
        native.pickerResult(id, uris.length > 0 ? uris[0] : '');
      }).catch((_err: BusinessError): void => {
        native.pickerResult(id, '');
      });
    } else {
      const options: picker.DocumentSelectOptions = { maxSelectNumber: 1 };
      if (mode === 'folder') {
        options.selectMode = picker.DocumentSelectMode.FOLDER;
      } else if (filters.length > 0) {
        options.fileSuffixFilters = [filters];
      }
      documentPicker.select(options).then((uris: string[]): void => {
        native.pickerResult(id, uris.length > 0 ? uris[0] : '');
      }).catch((_err: BusinessError): void => {
        native.pickerResult(id, '');
      });
    }
  }

  private isModifierKey(code: number): boolean {
    return code === 0 || code === 2045 || code === 2046 || code === 2047 ||
      code === 2048 || code === 2072 || code === 2073 || code === 2074 ||
      code === 2075 || code === 2076 || code === 2077 || code === 2078;
  }

  private isPrintableKey(event: KeyEvent): boolean {
    const code = event.keyCode;
    // Digits 0-9, star/pound; letters A-Z and comma/period. Deliberately exclude
    // 2012-2016 (arrow keys, Enter), which also fall inside the 2000-2044 range.
    if ((code >= 2000 && code <= 2011) || (code >= 2017 && code <= 2044)) {
      return true;
    }
    // Space and punctuation keys.
    if (code === 2050 || (code >= 2056 && code <= 2066)) {
      return true;
    }
    // Numpad digits and operators.
    if (code >= 2103 && code <= 2118) {
      return true;
    }
    return false;
  }

  // Keys owned by an active IME composition: Backspace/Delete edit the composing text,
  // arrows and PageUp/PageDown/Home/End move through the candidates, Enter commits the
  // candidate and Escape cancels the composition. They must reach the IME, not Winc.
  private isCompositionKey(code: number): boolean {
    return code === 2055 || code === 2071 || code === 2070 ||
      code === 2054 || code === 2119 || code === 2016 || code === 1 ||
      code === 2068 || code === 2069 || code === 2081 || code === 2082 ||
      (code >= 2012 && code <= 2015);
  }

  private resetImeComposition(): void {
    this.imeComposing = false;
    this.imeTrackedKeys = 0;
    this.previewShown = false;
    native.setComposing(0);
  }

  private handleImeKey(event: KeyEvent): boolean {
    const ctrl = event.getModifierKeyState !== undefined &&
      event.getModifierKeyState(['Ctrl']);
    const shift = event.getModifierKeyState !== undefined &&
      event.getModifierKeyState(['Shift']);
    const alt = event.getModifierKeyState !== undefined &&
      event.getModifierKeyState(['Alt']);
    if (this.isModifierKey(event.keyCode)) {
      return false;
    }
    if (this.imeComposing && this.isCompositionKey(event.keyCode)) {
      if (event.type === KeyType.Down) {
        if (event.keyCode === 2055 && !this.previewShown && this.imeTrackedKeys > 0) {
          // Backspace edits the IME composition. Once the last unit is gone, return to
          // normal Winc handling so the next Backspace deletes document/terminal text.
          this.imeTrackedKeys -= 1;
          if (this.imeTrackedKeys === 0) {
            this.resetImeComposition();
            native.imePreedit('');
          }
        } else if (event.keyCode === 2070) {
          // Escape cancels the composition.
          this.resetImeComposition();
          native.imePreedit('');
        }
      }
      return false;
    }
    if (!ctrl && !alt && this.isPrintableKey(event)) {
      if (event.type === KeyType.Down) {
        // The key goes to the system IME. Mark composition active in case this IME
        // composes without reporting PreviewText; if it commits immediately, onChange
        // clears the state right away.
        this.imeComposing = true;
        if (!this.previewShown) {
          this.imeTrackedKeys += 1;
        }
        native.setComposing(1);
      }
      return false;
    }
    let modifiers = 0;
    if (ctrl) {
      modifiers |= 1;
    }
    if (shift) {
      modifiers |= 2;
    }
    if (alt) {
      modifiers |= 4;
    }
    native.keyEvent(event.keyCode, event.type === KeyType.Down ? 0 : 1, modifiers);
    return true;
  }

  private handleSystemAction(request: string): void {
    const newline = request.indexOf('\n');
    const kind = newline >= 0 ? request.substring(0, newline) : request;
    const arg = newline >= 0 ? request.substring(newline + 1) : '';
    if (arg.length === 0) {
      return;
    }
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    if (kind === 'open_url') {
      const want: Want = {
        action: 'ohos.want.action.viewData',
        entities: ['entity.system.browsable'],
        uri: arg,
      };
      context.startAbility(want).catch((err: BusinessError): void => {
        console.error(`winc: open_url failed ${JSON.stringify(err)}`);
      });
    } else if (kind === 'open_path') {
      const want: Want = {
        action: 'ohos.want.action.viewData',
        uri: arg,
        flags: wantConstant.Flags.FLAG_AUTH_READ_URI_PERMISSION,
      };
      context.startAbility(want).catch((err: BusinessError): void => {
        console.error(`winc: open_path failed ${JSON.stringify(err)}`);
      });
    } else if (kind === 'reveal') {
      context.openLink('filemanager://openDirectory', { parameters: { 'fileUri': arg } })
        .catch((err: BusinessError): void => {
          console.error(`winc: reveal failed ${JSON.stringify(err)}`);
        });
    } else if (kind === 'trash') {
      fileManagerService.deleteToTrash(arg).catch((err: BusinessError): void => {
        console.error(`winc: trash failed ${JSON.stringify(err)}`);
      });
    }
  }

  private clearImeField(): void {
    // The hidden TextInput is only a bridge for the system IME. Clear its internal text
    // after each commit so the next commit does not carry earlier text again (notably in
    // the terminal, whose caret stays put while composing).
    try {
      this.imeController.deleteText();
    } catch (_e) {
    }
  }

  private handleImeChange(value: string, preview?: PreviewText): void {
    // previewText carries uncommitted composition (pinyin/candidates). Some IMEs do
    // not report preview updates through onChange at all and only deliver the final
    // committed value, so commit whenever value is non-empty even if preview is empty.
    if (preview !== undefined && preview.value.length > 0) {
      this.imeComposing = true;
      this.previewShown = true;
      this.imeTrackedKeys = 0;
      native.imePreedit(preview.value);
      native.setComposing(1);
      return;
    }
    if (value.length > 0) {
      this.resetImeComposition();
      native.imeCommit(value);
      this.clearImeField();
      return;
    }
    // An empty update is normally the result of clearImeField() after a commit.
    // Clear the native preedit if one was displayed, but do not re-enable composing.
    if (this.previewShown) {
      this.previewShown = false;
      native.imePreedit('');
    }
  }

  private requestImeFocus(): void {
    if (!this.imeActive || this.pastePrompt) {
      return;
    }
    try {
      this.getUIContext().getFocusController().requestFocus('wincIme');
    } catch (_e) {
    }
  }

  private restoreWincFocus(): void {
    setTimeout((): void => {
      try {
        const focus = this.getUIContext().getFocusController();
        focus.requestFocus(this.imeActive ? 'wincIme' : 'winc');
      } catch (_e) {
      }
    }, 60);
  }

  private submitPasteText(text: string): void {
    this.pastePrompt = false;
    native.submitClipboardText(text);
    this.restoreWincFocus();
  }

  aboutToAppear(): void {
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    const density = this.getUIContext().vp2px(1);
    native.setWakeListener((): void => {
      native.tick();
    });
    native.setClipboardListener((_event: string): void => {
      this.pastePrompt = true;
    });
    native.setPickerListener((request: string): void => {
      this.openPicker(request);
    });
    native.setSystemListener((request: string): void => {
      this.handleSystemAction(request);
    });
    native.setImeListener((state: string): void => {
      const parts = state.split('|');
      const active = parts.length >= 5 && parts[0] === '1';
      const wasActive = this.imeActive;
      if (!active) {
        this.resetImeComposition();
        native.imePreedit('');
      }
      this.imeActive = active;
      if (parts.length >= 5) {
        this.imeX = Number(parts[1]);
        this.imeY = Number(parts[2]);
        this.imeWidth = Math.max(2, Number(parts[3]));
        this.imeHeight = Math.max(18, Number(parts[4]));
      }
      if (active !== wasActive) {
        const focus = this.getUIContext().getFocusController();
        if (active) {
          setTimeout((): void => {
            try {
              focus.requestFocus('wincIme');
            } catch (_e) {
            }
          }, 80);
        } else {
          setTimeout((): void => {
            try {
              focus.requestFocus('winc');
            } catch (_e) {
            }
          }, 80);
        }
      }
    });
    native.start(context.filesDir, density);
    console.info(`winc: host module ${native.version()}, density ${density}`);
  }

  build() {
    Stack() {
      XComponent({ id: 'winc', type: 'surface', libraryname: 'winc_ohos' })
        .width('100%')
        .height('100%')
        .focusable(true)
        .focusOnTouch(false)
        .onTouch((event: TouchEvent) => {
          if (event.type === TouchType.Down && this.imeActive && !this.pastePrompt) {
            this.requestImeFocus();
          }
        })
        .onAxisEvent((event?: AxisEvent) => {
          if (event === undefined || event.action === AxisAction.NONE) {
            return;
          }
          let phase = 2;
          if (event.action === AxisAction.BEGIN) {
            phase = 0;
          } else if (event.action === AxisAction.END) {
            phase = 1;
          } else if (event.action === AxisAction.CANCEL) {
            phase = 3;
          }
          const mouseWheel = event.sourceTool === SourceTool.MOUSE ? 1 : 0;
          native.axis(
            event.getHorizontalAxisValue(),
            event.getVerticalAxisValue(),
            event.x,
            event.y,
            phase,
            mouseWheel,
          );
        })

      // Hidden IME bridge. It must never intercept pointer/touch events intended for
      // the XComponent; all input is handled by Winc. It stays programmatically focusable.
      TextInput({ controller: this.imeController })
        .id('wincIme')
        .focusable(true)
        .focusOnTouch(false)
        .type(InputType.Normal)
        .enablePreviewText(true)
        .showUnderline(false)
        .selectionMenuHidden(true)
        .padding(0)
        .borderRadius(0)
        .position({ x: this.imeActive ? this.imeX : -4000, y: this.imeActive ? this.imeY : -4000 })
        .width(this.imeActive ? this.imeWidth : 1)
        .height(this.imeActive ? this.imeHeight : 1)
        .hitTestBehavior(HitTestMode.None)
        .backgroundColor('#00000000')
        .fontColor('#00000000')
        .caretColor('#00000000')
        .onChange((value: string, preview?: PreviewText): void => {
          this.handleImeChange(value, preview);
        })
        .onEditChange((isEditing: boolean): void => {
          if (!isEditing && this.imeComposing) {
            this.resetImeComposition();
            native.imePreedit('');
          }
        })
        .onSubmit((_enterKey: EnterKeyType, event: SubmitEvent): void => {
          // Keep the hidden input focused/editable after Enter; otherwise ArkUI dismisses
          // the keyboard and drops the input connection, breaking subsequent IME input.
          event.keepEditableState();
          // Enter while composing confirms the candidate in the IME; don't also insert a
          // newline in the editor.
          if (this.imeComposing) {
            return;
          }
          native.keyEvent(2054, 0, 0);
          native.keyEvent(2054, 1, 0);
        })
        .onKeyPreIme((event: KeyEvent): boolean => {
          return this.handleImeKey(event);
        })
        .onBlur((): void => {
          if (this.imeActive && !this.pastePrompt) {
            setTimeout((): void => {
              this.requestImeFocus();
            }, 0);
          }
        })

      if (this.pastePrompt) {
        Column() {
          Column() {
            PasteButton()
              .padding({ top: 12, bottom: 12, left: 24, right: 24 })
              .onClick((_event: ClickEvent, result: PasteButtonOnClickResult, _error?: BusinessError): void => {
                if (result === PasteButtonOnClickResult.SUCCESS) {
                  pasteboard.getSystemPasteboard().getData().then((data: pasteboard.PasteData): void => {
                    const text = data.getPrimaryText();
                    this.submitPasteText(text ? text : '');
                  }).catch((_err: BusinessError): void => {
                    this.pastePrompt = false;
                    this.restoreWincFocus();
                  });
                } else {
                  this.pastePrompt = false;
                  this.restoreWincFocus();
                }
              })
            Button('取消')
              .fontSize(13)
              .height(34)
              .backgroundColor('#3A3A3A')
              .fontColor('#FFFFFF')
              .margin({ top: 10 })
              .onClick((): void => {
                this.pastePrompt = false;
                this.restoreWincFocus();
              })
          }
          .padding(20)
          .backgroundColor('#1E1E1E')
          .borderRadius(12)
        }
        .width('100%')
        .height('100%')
        .backgroundColor('#80000000')
        .justifyContent(FlexAlign.Center)
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#FFFFFF')
  }
}
