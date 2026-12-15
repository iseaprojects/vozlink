//! Vistas de la interfaz: cabecera, lobby, sala y confirmaciones.

use super::estilos::*;
use super::*;

impl VozLinkApp {
    // --- Cabecera -------------------------------------------------------------

    fn cabecera(&mut self, ui: &mut egui::Ui, p: &Paleta, view: &AppView) {
        let marco = Frame::default()
            .fill(p.barra)
            .inner_margin(Margin::symmetric(20, 10));
        let panel = egui::Panel::top("vozlink-cabecera")
            .frame(marco)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                    let painter = ui.painter();
                    painter.circle_filled(rect.center(), 17.0, p.acento);
                    painter.circle_stroke(
                        rect.center(),
                        16.0,
                        Stroke::new(2.0, Color32::from_rgb(0x7C, 0x87, 0xFF)),
                    );
                    painter.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "V",
                        fuerte(18.0),
                        Color32::WHITE,
                    );
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(
                            RichText::new("VozLink")
                                .font(fuerte(19.0))
                                .size(19.0)
                                .color(p.texto),
                        );
                        ui.label(
                            RichText::new("Voz por Steam · sin cuentas")
                                .size(11.0)
                                .color(p.tenue),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("v{VERSION}"))
                                .size(11.5)
                                .color(p.tenue),
                        );
                        let etiqueta_registro = if self.mostrar_registro {
                            "Ocultar registro"
                        } else {
                            "Mostrar registro"
                        };
                        if boton_secundario(ui, etiqueta_registro) {
                            self.mostrar_registro = !self.mostrar_registro;
                        }
                        self.boton_estado_steam(ui, p, view);
                    });
                });
            });
        ui.painter().hline(
            panel.response.rect.x_range(),
            panel.response.rect.bottom(),
            Stroke::new(1.0, p.borde),
        );
    }

    fn boton_estado_steam(&mut self, ui: &mut egui::Ui, p: &Paleta, view: &AppView) {
        match &view.steam {
            SteamUi::Starting => {
                Frame::default()
                    .fill(p.apagado)
                    .stroke(Stroke::new(1.0, p.borde))
                    .corner_radius(CornerRadius::same(20))
                    .inner_margin(Margin::symmetric(12, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(12.0).color(p.aviso));
                            ui.label(RichText::new("Iniciando Steam…").size(12.0).color(p.tenue));
                        });
                    });
            }
            SteamUi::Ready { id, code } => {
                Frame::default()
                    .fill(p.ok_suave)
                    .stroke(Stroke::new(1.0, Color32::from_rgb(0x1F, 0x4A, 0x38)))
                    .corner_radius(CornerRadius::same(20))
                    .inner_margin(Margin::symmetric(12, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                            ui.painter().circle_filled(r.center(), 4.0, p.ok);
                            ui.label(
                                RichText::new("Steam listo")
                                    .size(12.0)
                                    .color(p.ok)
                                    .font(fuerte(12.0)),
                            );
                            ui.label(RichText::new(code).font(mono(12.0)).color(p.texto));
                        });
                    })
                    .response
                    .on_hover_text(format!(
                        "GameServer anónimo · AppID 480\nSteamID {id}\nCódigo {code}"
                    ));
            }
            SteamUi::Failed(motivo) => {
                Frame::default()
                    .fill(p.error_suave)
                    .stroke(Stroke::new(1.0, Color32::from_rgb(0x5A, 0x2A, 0x2C)))
                    .corner_radius(CornerRadius::same(20))
                    .inner_margin(Margin::symmetric(12, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                            ui.painter().circle_filled(r.center(), 4.0, p.error);
                            ui.label(
                                RichText::new("Steam no disponible")
                                    .size(12.0)
                                    .color(p.error)
                                    .font(fuerte(12.0)),
                            );
                        });
                    })
                    .response
                    .on_hover_text(motivo.clone());
            }
        }
    }

    // --- Aviso ----------------------------------------------------------------

    fn banner_aviso(&mut self, ui: &mut egui::Ui, p: &Paleta, aviso: &Aviso) {
        let (color, fondo, borde) = match aviso.nivel {
            Nivel::Ok => (p.ok, p.ok_suave, Color32::from_rgb(0x1F, 0x4A, 0x38)),
            Nivel::Error => (p.error, p.error_suave, Color32::from_rgb(0x5A, 0x2A, 0x2C)),
            Nivel::Aviso => (p.aviso, p.aviso_suave, Color32::from_rgb(0x55, 0x42, 0x18)),
            Nivel::Info => (p.relay, p.tarjeta, p.borde),
        };
        Frame::default()
            .fill(fondo)
            .stroke(Stroke::new(1.0, borde))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(14, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, color);
                    ui.add(
                        egui::Label::new(RichText::new(&aviso.texto).size(12.5).color(p.texto))
                            .wrap(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if boton_secundario(ui, "Cerrar") {
                            self.core.enviar(CoreCmd::DescartarAviso);
                        }
                    });
                });
            });
    }

    // --- Lobby ----------------------------------------------------------------

    fn vista_lobby(&mut self, ui: &mut egui::Ui, p: &Paleta, view: &AppView, audio: &AudioShared) {
        ui.label(
            RichText::new("Charla de voz privada sobre Steam")
                .font(fuerte(22.0))
                .size(22.0)
                .color(p.texto),
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Crea una sala o únete con un código. Sin cuentas ni registro: Steam asigna una dirección anónima a cada proceso.",
            )
            .size(13.0)
            .color(p.tenue),
        );
        ui.add_space(14.0);

        // En ventanas estrechas las tarjetas se apilan en una sola columna.
        if ui.available_width() < ANCHO_COLUMNAS {
            self.tarjeta_apodo(ui, p);
            ui.add_space(4.0);
            self.tarjeta_crear_sala(ui, p, view);
            ui.add_space(4.0);
            self.tarjeta_unirse(ui, p, view);
            ui.add_space(4.0);
            self.tarjeta_steam(ui, p, view);
            ui.add_space(4.0);
            self.tarjeta_audio(ui, p, audio);
            ui.add_space(4.0);
            tarjeta_consejos(ui, p);
        } else {
            ui.columns(2, |cols| {
                let (izq, der) = cols.split_at_mut(1);
                let izq = &mut izq[0];
                let der = &mut der[0];

                self.tarjeta_apodo(izq, p);
                izq.add_space(4.0);
                self.tarjeta_crear_sala(izq, p, view);
                izq.add_space(4.0);
                self.tarjeta_unirse(izq, p, view);

                self.tarjeta_steam(der, p, view);
                der.add_space(4.0);
                self.tarjeta_audio(der, p, audio);
                der.add_space(4.0);
                tarjeta_consejos(der, p);
            });
        }
    }

    fn tarjeta_apodo(&mut self, ui: &mut egui::Ui, p: &Paleta) {
        tarjeta(ui, p, |ui| {
            seccion(ui, p, "Tu apodo", "Así te verán los demás en la sala.");
            etiqueta_campo(ui, p, "Nombre visible");
            campo_texto(ui, &mut self.apodo, "Invitado");
            ui.label(
                RichText::new(format!(
                    "{}/24 caracteres",
                    self.apodo.chars().count().min(24)
                ))
                .size(11.0)
                .color(p.tenue),
            );
        });
    }

    fn tarjeta_crear_sala(&mut self, ui: &mut egui::Ui, p: &Paleta, view: &AppView) {
        let listo = matches!(view.steam, SteamUi::Ready { .. });
        tarjeta(ui, p, |ui| {
            seccion(
                ui,
                p,
                "Crear una sala",
                "Tú serás el anfitrión: tu proceso recibe a los invitados y reenvía su audio.",
            );
            etiqueta_campo(ui, p, "Nombre de la sala");
            let pista_sala = format!("Sala de {}", self.apodo_efectivo());
            campo_texto(ui, &mut self.sala_nombre, &pista_sala);
            etiqueta_campo(ui, p, "PIN (opcional)");
            let resp = campo_texto(
                ui,
                &mut self.pin_crear,
                "Sin PIN: cualquiera con el código entra",
            );
            if resp.changed() {
                self.pin_crear.retain(|c| c.is_ascii_digit());
                self.pin_crear.truncate(12);
            }
            ui.label(
                RichText::new("Sólo dígitos, hasta 12. Si lo dejas vacío no se pide PIN.")
                    .size(11.0)
                    .color(p.tenue),
            );
            ui.add_space(4.0);
            let pulsado = boton_principal(ui, p, "Crear sala", listo, 150.0);
            if pulsado {
                let nombre = self.apodo_efectivo();
                let sala = self.sala_nombre.trim().to_string();
                let pin = self.pin_crear.clone();
                self.core.enviar(CoreCmd::CrearSala { nombre, sala, pin });
            }
            if !listo {
                ui.label(
                    RichText::new("Esperando a que Steam esté listo…")
                        .size(11.5)
                        .color(p.aviso),
                );
            }
        });
    }

    fn tarjeta_unirse(&mut self, ui: &mut egui::Ui, p: &Paleta, view: &AppView) {
        let listo = matches!(view.steam, SteamUi::Ready { .. });
        tarjeta(ui, p, |ui| {
            seccion(
                ui,
                p,
                "Unirse a una sala",
                "Pide al anfitrión su código de sala y escribe también su PIN si lo tiene.",
            );
            etiqueta_campo(ui, p, "Código de sala o SteamID");
            let resp_codigo = ui.add(
                egui::TextEdit::singleline(&mut self.codigo_unir)
                    .hint_text(
                        RichText::new("VZ-XXXX-XXXX-XXXX")
                            .font(mono(13.0))
                            .color(Color32::from_rgb(0x5E, 0x68, 0x79)),
                    )
                    .font(mono(13.5))
                    .desired_width(f32::INFINITY),
            );
            etiqueta_campo(ui, p, "PIN (si la sala lo pide)");
            campo_texto(ui, &mut self.pin_unir, "Déjalo vacío si no hay PIN");
            ui.checkbox(
                &mut self.forzar_relay,
                RichText::new("Forzar ruta por relay de Steam").size(12.5).color(p.texto),
            )
            .on_hover_text(
                "Fuerza todo el tráfico por los servidores relay de Steam (SDR). Útil si la ruta directa falla o tarda.",
            );
            ui.add_space(4.0);
            let habilitado = listo && !self.codigo_unir.trim().is_empty();
            let enter = resp_codigo.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let mut unirse = boton_principal(ui, p, "Unirse", habilitado, 150.0);
            if enter && habilitado {
                unirse = true;
            }
            if unirse {
                let nombre = self.apodo_efectivo();
                let codigo = self.codigo_unir.trim().to_string();
                let pin = self.pin_unir.clone();
                let forzar_relay = self.forzar_relay;
                self.core.enviar(CoreCmd::UnirseSala {
                    nombre,
                    codigo,
                    pin,
                    forzar_relay,
                });
            }
            if !listo {
                ui.label(
                    RichText::new("Esperando a que Steam esté listo…")
                        .size(11.5)
                        .color(p.aviso),
                );
            }
        });
    }

    fn tarjeta_steam(&mut self, ui: &mut egui::Ui, p: &Paleta, view: &AppView) {
        tarjeta(ui, p, |ui| match &view.steam {
            SteamUi::Starting => {
                seccion(
                    ui,
                    p,
                    "Tu dirección en Steam",
                    "Steam está asignando una dirección anónima a este proceso.",
                );
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0).color(p.acento));
                    ui.label(
                        RichText::new("Iniciando el GameServer anónimo (AppID 480)…")
                            .size(12.5)
                            .color(p.tenue),
                    );
                });
                ui.label(
                        RichText::new(
                            "Se está preparando el cliente embebido de Steam. Suele tardar uno o dos segundos.",
                        )
                        .size(11.5)
                        .color(p.tenue),
                    );
            }
            SteamUi::Failed(motivo) => {
                seccion(
                    ui,
                    p,
                    "Steam no disponible",
                    "No se pudo iniciar el cliente embebido.",
                );
                ui.label(RichText::new(motivo).size(12.5).color(p.error));
                ui.label(
                        RichText::new(
                            "Comprueba que steam_api64.dll, steamclient64.dll, tier0_s64.dll y vstdlib_s64.dll estén junto a vozlink.exe. El registro inferior tiene el detalle.",
                        )
                        .size(11.5)
                        .color(p.tenue),
                    );
            }
            SteamUi::Ready { id, code } => {
                seccion(
                        ui,
                        p,
                        "Tu dirección en Steam",
                        "Es tu código de proceso. Al crear una sala, tus invitados lo usan para conectarse a ti.",
                    );
                Frame::default()
                    .fill(p.campo)
                    .stroke(Stroke::new(1.0, p.borde))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(code).font(mono(18.0)).color(p.texto));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let _ = self.boton_copiar(ui, code);
                            });
                        });
                    });
                ui.add_space(2.0);
                fila_dato(ui, p, "SteamID", &id.to_string());
                ui.label(
                        RichText::new(
                            "Dirección anónima de GameServer (AppID 480): no hace falta cuenta de Steam ni iniciar sesión.",
                        )
                        .size(11.0)
                        .color(p.tenue),
                    );
            }
        });
    }

    // --- Audio ----------------------------------------------------------------

    fn tarjeta_audio(&mut self, ui: &mut egui::Ui, p: &Paleta, audio: &AudioShared) {
        tarjeta(ui, p, |ui| {
            seccion(
                ui,
                p,
                "Audio",
                "Micrófono, altavoces y procesado de la voz (Opus 48 kHz mono, 20 ms).",
            );

            // --- Micrófono ---
            etiqueta_campo(ui, p, "Micrófono");
            let texto_micro = match &audio.input_selected {
                Some(nombre) => recortar(nombre, 40),
                None => match &audio.input_default {
                    Some(def) => recortar(&format!("Predeterminado — {def}"), 40),
                    None => "Predeterminado del sistema".to_string(),
                },
            };
            let mut elegido_micro: Option<Option<String>> = None;
            egui::ComboBox::from_id_salt("vozlink-micro")
                .width(ui.available_width())
                .selected_text(RichText::new(texto_micro).size(12.5).color(p.texto))
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(
                            audio.input_selected.is_none(),
                            "Predeterminado del sistema",
                        )
                        .clicked()
                    {
                        elegido_micro = Some(None);
                    }
                    for disp in &audio.input_devices {
                        let activo = audio.input_selected.as_deref() == Some(disp.as_str());
                        if ui.selectable_label(activo, disp).clicked() {
                            elegido_micro = Some(Some(disp.clone()));
                        }
                    }
                });
            if let Some(sel) = elegido_micro {
                self.core.enviar(CoreCmd::ElegirMicrofono(sel));
            }
            if let Some(err) = &audio.input_error {
                ui.label(
                    RichText::new(format!("Micrófono: {err}"))
                        .size(11.5)
                        .color(p.error),
                );
            } else if let Some(activo) = &audio.input_active {
                let formato = audio.input_format.as_deref().unwrap_or("formato nativo");
                ui.label(
                    RichText::new(format!("Abierto: {} ({formato})", recortar(activo, 34)))
                        .size(11.0)
                        .color(p.tenue),
                );
            }

            // --- Altavoz ---
            etiqueta_campo(ui, p, "Altavoz / auriculares");
            let texto_salida = match &audio.output_selected {
                Some(nombre) => recortar(nombre, 40),
                None => match &audio.output_default {
                    Some(def) => recortar(&format!("Predeterminado — {def}"), 40),
                    None => "Predeterminado del sistema".to_string(),
                },
            };
            let mut elegido_salida: Option<Option<String>> = None;
            egui::ComboBox::from_id_salt("vozlink-salida")
                .width(ui.available_width())
                .selected_text(RichText::new(texto_salida).size(12.5).color(p.texto))
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(
                            audio.output_selected.is_none(),
                            "Predeterminado del sistema",
                        )
                        .clicked()
                    {
                        elegido_salida = Some(None);
                    }
                    for disp in &audio.output_devices {
                        let activo = audio.output_selected.as_deref() == Some(disp.as_str());
                        if ui.selectable_label(activo, disp).clicked() {
                            elegido_salida = Some(Some(disp.clone()));
                        }
                    }
                });
            if let Some(sel) = elegido_salida {
                self.core.enviar(CoreCmd::ElegirAltavoz(sel));
            }
            if let Some(err) = &audio.output_error {
                ui.label(
                    RichText::new(format!("Altavoz: {err}"))
                        .size(11.5)
                        .color(p.error),
                );
            } else if let Some(activo) = &audio.output_active {
                let formato = audio.output_format.as_deref().unwrap_or("formato nativo");
                ui.label(
                    RichText::new(format!("Abierto: {} ({formato})", recortar(activo, 34)))
                        .size(11.0)
                        .color(p.tenue),
                );
            }
            if boton_secundario(ui, "Actualizar dispositivos") {
                self.core.enviar(CoreCmd::RefrescarDispositivos);
            }

            ui.add_space(3.0);
            divisor(ui, p);
            ui.add_space(3.0);

            // --- Medidor y puerta ---
            let silenciado = audio.muted || audio.deafened;
            let abierto = audio.gate_open && !silenciado && audio.in_room;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Nivel de entrada").size(12.0).color(p.tenue));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let estado = if silenciado {
                        ("Micrófono silenciado", p.tenue)
                    } else if abierto {
                        ("Enviando voz", p.ok)
                    } else {
                        ("Puerta cerrada", p.tenue)
                    };
                    ui.label(
                        RichText::new(estado.0)
                            .size(11.5)
                            .color(estado.1)
                            .font(fuerte(11.5)),
                    );
                });
            });
            let umbral_pos = (audio.gate_threshold.max(0.0).sqrt() * 1.6).clamp(0.0, 1.0);
            medidor_nivel(
                ui,
                p,
                ui.available_width(),
                14.0,
                audio.mic_level,
                umbral_pos,
                abierto,
                silenciado,
            );
            ui.label(
                RichText::new("La marca amarilla es el umbral de la puerta de ruido.")
                    .size(11.0)
                    .color(p.tenue),
            );

            // --- Controles ---
            let mut ganancia_db =
                (20.0 * audio.mic_gain.max(1e-4).log10()).clamp(MIC_GAIN_MIN_DB, MIC_GAIN_MAX_DB);
            if ui
                .add(
                    egui::Slider::new(&mut ganancia_db, MIC_GAIN_MIN_DB..=MIC_GAIN_MAX_DB)
                        .text("Ganancia del micrófono")
                        .suffix(" dB")
                        .step_by(0.5),
                )
                .on_hover_text("Amplifica o atenúa la señal antes de la puerta y del codificador.")
                .changed()
            {
                self.core.enviar(CoreCmd::AjustarGananciaMicro(
                    10f32.powf(ganancia_db / 20.0),
                ));
            }

            let mut puerta_db =
                (20.0 * audio.gate_threshold.max(1e-5).log10()).clamp(GATE_DB_MIN, GATE_DB_MAX);
            if ui
                .add(
                    egui::Slider::new(&mut puerta_db, GATE_DB_MIN..=GATE_DB_MAX)
                        .text("Puerta de ruido")
                        .suffix(" dB")
                        .step_by(0.5),
                )
                .on_hover_text(
                    "Si el nivel de entrada no supera este umbral, no se envía audio. Bájalo si te cortas al hablar.",
                )
                .changed()
            {
                self.core
                    .enviar(CoreCmd::AjustarPuertaRuido(10f32.powf(puerta_db / 20.0)));
            }

            let mut volumen = (audio.master_volume * 100.0).clamp(0.0, VOLUME_MAX * 100.0);
            if ui
                .add(
                    egui::Slider::new(&mut volumen, 0.0..=(VOLUME_MAX * 100.0))
                        .text("Volumen general")
                        .suffix(" %")
                        .step_by(1.0),
                )
                .on_hover_text("Volumen de todo lo que oyes de la sala.")
                .changed()
            {
                self.core
                    .enviar(CoreCmd::AjustarVolumenGeneral(volumen / 100.0));
            }
        });
    }

    // --- Conectando -----------------------------------------------------------

    fn vista_uniendo(
        &mut self,
        ui: &mut egui::Ui,
        p: &Paleta,
        view: &AppView,
        audio: &AudioShared,
    ) {
        tarjeta(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(24.0).color(p.acento));
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(
                        RichText::new("Conectando a la sala…")
                            .font(fuerte(19.0))
                            .size(19.0)
                            .color(p.texto),
                    );
                    let codigo = view.codigo_sala.as_deref().unwrap_or("—");
                    ui.label(
                        RichText::new(format!(
                            "{codigo} · {:.0} s",
                            view.fase_desde.elapsed().as_secs_f32()
                        ))
                        .font(mono(12.5))
                        .color(p.tenue),
                    );
                });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Se está abriendo la conexión con el anfitrión a través de Steam (ruta directa o relay SDR) y esperando su bienvenida. Puede tardar unos segundos.",
                )
                .size(12.5)
                .color(p.tenue),
            );
            ui.add_space(4.0);
            if boton_peligro(ui, p, "Cancelar", true, 130.0) {
                self.core.enviar(CoreCmd::SalirDeSala);
            }
        });
        ui.add_space(8.0);
        self.tarjeta_audio(ui, p, audio);
    }

    // --- Sala -----------------------------------------------------------------

    fn vista_sala(&mut self, ui: &mut egui::Ui, p: &Paleta, view: &AppView, audio: &AudioShared) {
        self.cabecera_sala(ui, p, view);
        ui.add_space(6.0);
        self.tarjeta_participantes(ui, p, view, audio);
        ui.add_space(6.0);
        if ui.available_width() < ANCHO_COLUMNAS {
            self.tarjeta_audio(ui, p, audio);
            ui.add_space(6.0);
            self.tarjeta_conexion(ui, p, view);
            ui.add_space(4.0);
            self.tarjeta_sesion(ui, p, view, audio);
            if view.rol == Some(Rol::Anfitrion) && !view.bloqueados.is_empty() {
                ui.add_space(4.0);
                self.tarjeta_bloqueados(ui, p, view);
            }
        } else {
            ui.columns(2, |cols| {
                let (izq, der) = cols.split_at_mut(1);
                let izq = &mut izq[0];
                let der = &mut der[0];
                self.tarjeta_audio(izq, p, audio);
                self.tarjeta_conexion(der, p, view);
                der.add_space(4.0);
                self.tarjeta_sesion(der, p, view, audio);
                if view.rol == Some(Rol::Anfitrion) && !view.bloqueados.is_empty() {
                    der.add_space(4.0);
                    self.tarjeta_bloqueados(der, p, view);
                }
            });
        }
    }

    fn cabecera_sala(&mut self, ui: &mut egui::Ui, p: &Paleta, view: &AppView) {
        let es_anfitrion = view.rol == Some(Rol::Anfitrion);
        tarjeta(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(
                        RichText::new("SALA DE VOZ")
                            .size(10.5)
                            .color(p.tenue)
                            .font(fuerte(10.5)),
                    );
                    ui.horizontal(|ui| {
                        let nombre = if view.nombre_sala.is_empty() {
                            "Sala de VozLink"
                        } else {
                            view.nombre_sala.as_str()
                        };
                        ui.label(
                            RichText::new(nombre)
                                .font(fuerte(21.0))
                                .size(21.0)
                                .color(p.texto),
                        );
                        if es_anfitrion {
                            insignia(ui, p, "Anfitrión", p.acento, p.acento_suave);
                        } else {
                            insignia(ui, p, "Invitado", p.relay, p.apagado);
                        }
                        if view.sala_con_pin {
                            insignia(ui, p, "Con PIN", p.aviso, p.aviso_suave);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Código de la sala").size(11.5).color(p.tenue));
                        if let Some(codigo) = &view.codigo_sala {
                            ui.label(RichText::new(codigo).font(mono(13.5)).color(p.texto));
                            let _ = self.boton_copiar(ui, codigo);
                        }
                    });
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let etiqueta = if es_anfitrion {
                        "Cerrar sala"
                    } else {
                        "Salir de la sala"
                    };
                    if boton_peligro(ui, p, etiqueta, true, 150.0) {
                        if es_anfitrion {
                            self.confirmacion = Some(Confirmacion::CerrarSala);
                        } else {
                            self.core.enviar(CoreCmd::SalirDeSala);
                        }
                    }
                });
            });
        });
    }

    fn tarjeta_participantes(
        &mut self,
        ui: &mut egui::Ui,
        p: &Paleta,
        view: &AppView,
        audio: &AudioShared,
    ) {
        let es_anfitrion_local = view.rol == Some(Rol::Anfitrion);
        tarjeta(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Participantes")
                        .font(fuerte(15.5))
                        .size(15.5)
                        .color(p.texto),
                );
                insignia(
                    ui,
                    p,
                    &format!(
                        "{}/{}",
                        view.participantes.len(),
                        crate::protocol::MAX_PARTICIPANTS
                    ),
                    p.tenue,
                    p.apagado,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(if es_anfitrion_local {
                            "Tu equipo mezcla y reenvía el audio de los invitados."
                        } else {
                            "Tu audio viaja al anfitrión, que lo reparte al resto."
                        })
                        .size(11.5)
                        .color(p.tenue),
                    );
                });
            });
            ui.add_space(2.0);
            divisor(ui, p);
            ui.add_space(4.0);

            if view.participantes.is_empty() {
                ui.label(
                    RichText::new("Todavía no hay nadie en la sala.")
                        .size(12.5)
                        .italics()
                        .color(p.tenue),
                );
                return;
            }

            for parte in &view.participantes {
                self.fila_participante(ui, p, view, audio, parte, es_anfitrion_local);
                ui.add_space(2.0);
            }
        });
    }

    fn fila_participante(
        &mut self,
        ui: &mut egui::Ui,
        p: &Paleta,
        view: &AppView,
        audio: &AudioShared,
        parte: &ParticipanteVista,
        es_anfitrion_local: bool,
    ) {
        let (fondo, borde) = if parte.hablando {
            (p.ok_suave, p.ok)
        } else {
            (p.fondo, p.borde)
        };
        Frame::default()
            .fill(fondo)
            .stroke(Stroke::new(1.0, borde))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    avatar(ui, p, &parte.nombre, parte.hablando, 40.0);
                    ui.add_space(2.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal(|ui| {
                            let nombre = recortar(&parte.nombre, 28);
                            ui.label(
                                RichText::new(nombre)
                                    .font(fuerte(14.0))
                                    .size(14.0)
                                    .color(p.texto),
                            );
                            if parte.es_yo {
                                insignia(ui, p, "Tú", p.acento, p.acento_suave);
                            }
                            if parte.es_anfitrion {
                                insignia(ui, p, "Anfitrión", p.ok, p.ok_suave);
                            }
                            if parte.silenciado {
                                insignia(ui, p, "Silenciado", p.error, p.error_suave);
                            }
                            if parte.ensordecido {
                                insignia(ui, p, "Ensordecido", p.aviso, p.aviso_suave);
                            }
                            if parte.hablando {
                                insignia(ui, p, "Hablando", p.ok, p.ok_suave);
                            }
                        });
                        let telemetria = texto_telemetria(parte, view);
                        ui.label(RichText::new(telemetria).size(11.5).color(p.tenue));
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if es_anfitrion_local && !parte.es_yo && !parte.es_anfitrion {
                            if boton_secundario_color(ui, p.error, "Bloquear") {
                                self.confirmacion = Some(Confirmacion::Bloquear {
                                    id: parte.id,
                                    nombre: parte.nombre.clone(),
                                });
                            }
                            if boton_secundario(ui, "Expulsar") {
                                self.confirmacion = Some(Confirmacion::Expulsar {
                                    id: parte.id,
                                    nombre: parte.nombre.clone(),
                                });
                            }
                        }
                        if !parte.es_yo {
                            let mut vol = audio.peer_volumes.get(&parte.id).copied().unwrap_or(1.0);
                            ui.add(egui::Slider::new(&mut vol, 0.0..=VOLUME_MAX).show_value(false))
                                .on_hover_text("Volumen de este participante");
                            ui.label(
                                RichText::new(format!("{:.0}%", vol * 100.0))
                                    .size(11.0)
                                    .color(p.tenue)
                                    .font(mono(11.0)),
                            );
                            ui.label(RichText::new("Vol.").size(11.0).color(p.tenue));
                            if (vol - audio.peer_volumes.get(&parte.id).copied().unwrap_or(1.0))
                                .abs()
                                > f32::EPSILON
                            {
                                self.core.enviar(CoreCmd::AjustarVolumenPeer {
                                    id: parte.id,
                                    volumen: vol,
                                });
                            }
                        }
                    });
                });
            });
    }

    fn tarjeta_conexion(&mut self, ui: &mut egui::Ui, p: &Paleta, view: &AppView) {
        tarjeta(ui, p, |ui| match view.rol {
            Some(Rol::Anfitrion) => {
                seccion(
                    ui,
                    p,
                    "Tu sala",
                    "Los invitados se conectan a este proceso; tú reparte su audio al resto.",
                );
                etiqueta_campo(ui, p, "Código para invitar");
                if let Some(codigo) = &view.codigo_sala {
                    Frame::default()
                        .fill(p.campo)
                        .stroke(Stroke::new(1.0, p.borde))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(codigo).font(mono(16.0)).color(p.texto));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let _ = self.boton_copiar(ui, codigo);
                                });
                            });
                        });
                }
                ui.add_space(2.0);
                fila_dato(ui, p, "Puerto virtual 0", "Ruta directa (ICE)");
                fila_dato(ui, p, "Puerto virtual 1", "Relay SDR de Steam");
                ui.label(
                        RichText::new(
                            "Comparte el código y el PIN (si lo hay). Los bloqueos se recuerdan mientras VozLink siga abierto.",
                        )
                        .size(11.0)
                        .color(p.tenue),
                    );
            }
            Some(Rol::Invitado) => {
                seccion(
                    ui,
                    p,
                    "Enlace con el anfitrión",
                    "Todo tu audio viaja al anfitrión y él lo reparte entre los invitados.",
                );
                let e = view.enlace_propio.clone().unwrap_or_default();
                let ruta = match e.relay {
                    Some(true) => "Relay SDR de Steam",
                    Some(false) => "Ruta directa P2P",
                    None => "Estableciendo…",
                };
                fila_dato(ui, p, "Ruta", ruta);
                fila_dato(
                    ui,
                    p,
                    "Puerto virtual",
                    &e.vport.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                );
                fila_dato(
                    ui,
                    p,
                    "Ping (aplicación)",
                    &e.ping_ms
                        .map(|v| format!("{v} ms"))
                        .unwrap_or_else(|| "midiendo…".into()),
                );
                fila_dato(
                    ui,
                    p,
                    "Ping (transporte)",
                    &e.ping_transporte_ms
                        .map(|v| format!("{v} ms"))
                        .unwrap_or_else(|| "—".into()),
                );
                if let Some(host_id) = view.host_steam_id {
                    fila_dato(ui, p, "SteamID del anfitrión", &host_id.to_string());
                }
                ui.label(
                        RichText::new(
                            "Las llamadas entre invitados no van directas: pasan siempre por el anfitrión.",
                        )
                        .size(11.0)
                        .color(p.tenue),
                    );
            }
            None => {}
        });
    }

    fn tarjeta_sesion(
        &mut self,
        ui: &mut egui::Ui,
        p: &Paleta,
        view: &AppView,
        audio: &AudioShared,
    ) {
        tarjeta(ui, p, |ui| {
            seccion(
                ui,
                p,
                "Sesión y audio",
                "Contadores en tiempo real de este proceso.",
            );
            let drops_captura = audio.input_drops.load(std::sync::atomic::Ordering::Relaxed);
            fila_dato(
                ui,
                p,
                "Tramas de voz enviadas",
                &audio.tx_voice_frames.to_string(),
            );
            fila_dato(ui, p, "Bytes codificados", &audio.tx_bytes.to_string());
            fila_dato(
                ui,
                p,
                "Tramas de voz recibidas",
                &audio.rx_voice_frames.to_string(),
            );
            fila_dato(
                ui,
                p,
                "Tramas ocultadas (PLC/FEC)",
                &audio.plc_frames.to_string(),
            );
            fila_dato(
                ui,
                p,
                "Descartes del jitter buffer",
                &view.descartes_buffer.to_string(),
            );
            fila_dato(
                ui,
                p,
                "Errores de audio",
                &(audio.encode_errors + audio.decode_errors).to_string(),
            );
            fila_dato(
                ui,
                p,
                "Bloques de captura perdidos",
                &drops_captura.to_string(),
            );
            if audio.tx_voice_frames > 0 || audio.rx_voice_frames > 0 {
                let _ = view;
            }
            ui.label(
                RichText::new(
                    "Cada 20 ms se codifica una trama Opus. El jitter buffer guarda 40 ms antes de reproducir y oculta pérdidas pequeñas con FEC o PLC.",
                )
                .size(11.0)
                .color(p.tenue),
            );
        });
    }

    fn tarjeta_bloqueados(&mut self, ui: &mut egui::Ui, p: &Paleta, view: &AppView) {
        tarjeta(ui, p, |ui| {
            seccion(
                ui,
                p,
                "Invitados bloqueados",
                "No pueden volver a entrar mientras VozLink siga abierto.",
            );
            for steam_id in &view.bloqueados {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::code::encode_room_code(*steam_id))
                            .font(mono(12.5))
                            .color(p.texto),
                    );
                    ui.label(
                        RichText::new(steam_id.to_string())
                            .size(11.0)
                            .color(p.tenue),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if boton_secundario(ui, "Desbloquear") {
                            self.core.enviar(CoreCmd::Desbloquear {
                                steam_id: *steam_id,
                            });
                        }
                    });
                });
            }
        });
    }

    // --- Barra de control de voz ---------------------------------------------

    fn barra_control(
        &mut self,
        ui: &mut egui::Ui,
        p: &Paleta,
        view: &AppView,
        audio: &AudioShared,
    ) {
        let marco = Frame::default()
            .fill(p.barra)
            .inner_margin(Margin::symmetric(20, 9));
        let panel = egui::Panel::bottom("vozlink-control")
            .resizable(false)
            .frame(marco)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    // Micrófono
                    let micro_activo = !audio.muted && !audio.deafened;
                    let etiqueta_micro = if audio.deafened {
                        "Micro bloqueado por sordera"
                    } else if audio.muted {
                        "Micro silenciado"
                    } else {
                        "Micro activo"
                    };
                    let (color_micro, fondo_micro, borde_micro) = if micro_activo {
                        (p.ok, p.ok_suave, p.ok)
                    } else {
                        (p.error, p.error_suave, Color32::from_rgb(0x5A, 0x2A, 0x2C))
                    };
                    let resp_micro = ui.add_enabled(
                        !audio.deafened,
                        egui::Button::new(
                            RichText::new(etiqueta_micro)
                                .size(12.5)
                                .color(color_micro)
                                .font(fuerte(12.5)),
                        )
                        .fill(fondo_micro)
                        .stroke(Stroke::new(1.0, borde_micro))
                        .corner_radius(CornerRadius::same(18))
                        .min_size(vec2(168.0, 34.0)),
                    );
                    if resp_micro.clicked() {
                        self.core.enviar(CoreCmd::CambiarSilencio(!audio.muted));
                    }
                    if audio.deafened {
                        resp_micro.on_hover_text("Desactiva primero el silenciamiento del audio para volver a hablar.");
                    } else if audio.muted {
                        resp_micro.on_hover_text("Pulsa para volver a activar el micrófono.");
                    } else {
                        resp_micro.on_hover_text("Pulsa para silenciar el micrófono.");
                    }

                    // Audio de salida
                    let etiqueta_audio = if audio.deafened {
                        "Audio silenciado"
                    } else {
                        "Audio activo"
                    };
                    let (color_audio, fondo_audio, borde_audio) = if audio.deafened {
                        (p.error, p.error_suave, Color32::from_rgb(0x5A, 0x2A, 0x2C))
                    } else {
                        (p.texto, p.control, p.borde)
                    };
                    let resp_audio = ui.add(
                        egui::Button::new(
                            RichText::new(etiqueta_audio)
                                .size(12.5)
                                .color(color_audio)
                                .font(fuerte(12.5)),
                        )
                        .fill(fondo_audio)
                        .stroke(Stroke::new(1.0, borde_audio))
                        .corner_radius(CornerRadius::same(18))
                        .min_size(vec2(150.0, 34.0)),
                    );
                    if resp_audio.clicked() {
                        self.core.enviar(CoreCmd::CambiarSordera(!audio.deafened));
                    }
                    resp_audio.on_hover_text(
                        "Silenciar el audio silencia también tu micrófono; al reactivarlo se recupera el estado anterior.",
                    );

                    // Medidor compacto
                    let umbral_pos = (audio.gate_threshold.max(0.0).sqrt() * 1.6).clamp(0.0, 1.0);
                    let silenciado = audio.muted || audio.deafened;
                    medidor_nivel(
                        ui,
                        p,
                        150.0,
                        10.0,
                        audio.mic_level,
                        umbral_pos,
                        audio.gate_open && !silenciado,
                        silenciado,
                    );

                    let (texto_voz, color_voz) = if view.hablando_yo {
                        ("Hablando", p.ok)
                    } else if silenciado {
                        ("En silencio", p.tenue)
                    } else {
                        ("En escucha", p.tenue)
                    };
                    ui.label(
                        RichText::new(texto_voz)
                            .size(12.0)
                            .color(color_voz)
                            .font(fuerte(12.0)),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} en la sala · TX {} · RX {}",
                                view.participantes.len(),
                                audio.tx_voice_frames,
                                audio.rx_voice_frames
                            ))
                            .size(11.5)
                            .color(p.tenue),
                        );
                    });
                });
            });
        ui.painter().hline(
            panel.response.rect.x_range(),
            panel.response.rect.top(),
            Stroke::new(1.0, p.borde),
        );
    }

    // --- Registro -------------------------------------------------------------

    fn panel_registro(&mut self, ui: &mut egui::Ui, p: &Paleta, view: &AppView) {
        let marco = Frame::default()
            .fill(p.tarjeta)
            .inner_margin(Margin::symmetric(20, 8));
        let panel = egui::Panel::bottom("vozlink-registro")
            .resizable(true)
            .default_size(170.0)
            .size_range(egui::Rangef::new(96.0, 420.0))
            .frame(marco)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Registro")
                            .font(fuerte(14.0))
                            .size(14.0)
                            .color(p.texto),
                    );
                    ui.label(
                        RichText::new("· arrastra el borde superior para cambiar el alto")
                            .size(10.5)
                            .color(p.tenue),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if boton_secundario(ui, "Limpiar") {
                            self.core.enviar(CoreCmd::LimpiarRegistro);
                        }
                        if boton_secundario(ui, "Copiar") {
                            let texto = view
                                .registro
                                .iter()
                                .map(|l| l.texto.as_str())
                                .collect::<Vec<_>>()
                                .join("\r\n");
                            let ctx = ui.ctx().clone();
                            self.copiar(&ctx, &texto);
                        }
                    });
                });
                ui.add_space(5.0);
                divisor(ui, p);
                ui.add_space(5.0);

                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 3.0;
                        if view.registro.is_empty() {
                            ui.label(
                                RichText::new("Sin actividad todavía.")
                                    .size(12.0)
                                    .italics()
                                    .color(p.tenue),
                            );
                        }
                        for linea in &view.registro {
                            let color = match linea.nivel {
                                Nivel::Info => p.log,
                                Nivel::Ok => p.ok,
                                Nivel::Aviso => p.aviso,
                                Nivel::Error => p.error,
                            };
                            ui.add(egui::Label::new(
                                RichText::new(&linea.texto)
                                    .monospace()
                                    .size(11.5)
                                    .color(color),
                            ));
                        }
                    });
            });
        ui.painter().hline(
            panel.response.rect.x_range(),
            panel.response.rect.top(),
            Stroke::new(1.0, p.borde),
        );
    }

    // --- Confirmaciones -------------------------------------------------------

    fn mostrar_confirmacion(&mut self, ctx: &egui::Context, view: &AppView, p: &Paleta) {
        if view.fase != Fase::EnSala {
            self.confirmacion = None;
            return;
        }
        let Some(confirmacion) = self.confirmacion.take() else {
            return;
        };

        let (titulo, mensaje, etiqueta) = match &confirmacion {
            Confirmacion::CerrarSala => (
                "¿Cerrar la sala?".to_string(),
                "Se desconectará a todos los participantes y la sala dejará de existir para todos."
                    .to_string(),
                "Cerrar sala",
            ),
            Confirmacion::Expulsar { nombre, .. } => (
                format!("¿Expulsar a {nombre}?"),
                "Saldrá de la sala ahora mismo. Podrá volver a entrar con el código y el PIN."
                    .to_string(),
                "Expulsar",
            ),
            Confirmacion::Bloquear { nombre, .. } => (
                format!("¿Bloquear a {nombre}?"),
                "Se le expulsará y no podrá volver a entrar mientras VozLink siga abierto en este equipo."
                    .to_string(),
                "Bloquear",
            ),
        };
        let mut confirmada = false;
        let mut cancelada = false;

        let modal = egui::Modal::new(egui::Id::unique("vozlink-confirmacion"))
            .frame(
                Frame::default()
                    .fill(p.tarjeta)
                    .stroke(Stroke::new(1.0, p.borde))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(20)),
            )
            .show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(
                    RichText::new(&titulo)
                        .font(fuerte(17.0))
                        .size(17.0)
                        .color(p.texto),
                );
                ui.add_space(6.0);
                ui.label(RichText::new(&mensaje).size(12.5).color(p.tenue));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if boton_peligro(ui, p, etiqueta, true, 138.0) {
                        confirmada = true;
                    }
                    if boton_secundario(ui, "Cancelar") {
                        cancelada = true;
                    }
                });
            });

        if modal.should_close() {
            cancelada = true;
        }

        if confirmada {
            match confirmacion {
                Confirmacion::CerrarSala => self.core.enviar(CoreCmd::SalirDeSala),
                Confirmacion::Expulsar { id, .. } => self.core.enviar(CoreCmd::Expulsar { id }),
                Confirmacion::Bloquear { id, .. } => self.core.enviar(CoreCmd::Bloquear { id }),
            }
        } else if !cancelada {
            self.confirmacion = Some(confirmacion);
        }
    }
}

fn texto_telemetria(parte: &ParticipanteVista, view: &AppView) -> String {
    if parte.es_yo {
        return if parte.es_anfitrion {
            "Tú · anfitrión de la sala".to_string()
        } else {
            "Tú · invitado".to_string()
        };
    }
    if view.rol == Some(Rol::Invitado) && !parte.es_anfitrion {
        return "Su audio llega a través del anfitrión".to_string();
    }
    let mut partes: Vec<String> = Vec::new();
    match parte.relay {
        Some(true) => partes.push("Relay SDR".to_string()),
        Some(false) => partes.push("Ruta directa".to_string()),
        None => {}
    }
    if let Some(vport) = parte.vport {
        partes.push(format!("vport {vport}"));
    }
    match parte.ping_ms {
        Some(ms) => partes.push(format!("ping {ms} ms")),
        None => {
            if view.fase == Fase::EnSala && view.fase_desde.elapsed() > Duration::from_secs(3) {
                partes.push("ping —".to_string());
            }
        }
    }
    if parte.tramas_voz > 0 {
        partes.push(format!("{} tramas", parte.tramas_voz));
    }
    if partes.is_empty() {
        "Conectado · midiendo enlace…".to_string()
    } else {
        partes.join(" · ")
    }
}

fn tarjeta_consejos(ui: &mut egui::Ui, p: &Paleta) {
    tarjeta(ui, p, |ui| {
        seccion(
            ui,
            p,
            "Cómo funciona VozLink",
            "Voz sobre Steam sin cuentas.",
        );
        for (titulo, texto) in [
            (
                "Steam anónimo",
                "Cada VozLink abre un GameServer anónimo (AppID 480) con el cliente embebido de Steam. No hay login ni claves.",
            ),
            (
                "Sala en estrella",
                "El anfitrión acepta a los invitados y reenvía el audio entre ellos. Los invitados sólo hablan con el anfitrión.",
            ),
            (
                "Voz ligera",
                "Opus a 48 kHz mono, 32 kbps y tramas de 20 ms. La puerta de ruido evita enviar silencio y el jitter buffer de 40 ms absorbe la red.",
            ),
        ] {
            ui.label(RichText::new(titulo).size(12.5).color(p.texto).font(fuerte(12.5)));
            ui.label(RichText::new(texto).size(11.5).color(p.tenue));
            ui.add_space(2.0);
        }
    });
}

impl eframe::App for VozLinkApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let [r, g, b, _] = paleta().fondo.to_normalized_gamma_f32();
        [r, g, b, 1.0]
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let audio = self.core.audio.shared();
        let prefs = Preferencias {
            apodo: self.apodo.clone(),
            sala_nombre: self.sala_nombre.clone(),
            forzar_relay: self.forzar_relay,
            mostrar_registro: self.mostrar_registro,
            volumen_general: Some(audio.master_volume),
            ganancia_micro_db: Some(20.0 * audio.mic_gain.max(1e-4).log10()),
            puerta_ruido_db: Some(20.0 * audio.gate_threshold.max(1e-5).log10()),
            microfono: audio.input_selected.clone(),
            altavoz: audio.output_selected.clone(),
        };
        eframe::set_value(storage, CLAVE_PREFERENCIAS, &prefs);
    }

    fn ui(&mut self, ui: &mut egui::Ui, marco: &mut eframe::Frame) {
        // Barra de título oscura en cuanto eframe nos da la ventana nativa.
        #[cfg(windows)]
        if self.hwnd == 0 {
            if let Ok(handle) = marco.window_handle() {
                if let RawWindowHandle::Win32(nativa) = handle.as_raw() {
                    self.hwnd = nativa.hwnd.get();
                    titulo_oscuro(self.hwnd);
                }
            }
        }
        #[cfg(not(windows))]
        let _ = &marco;

        let view = bloquear(&self.core.view).clone();
        let audio = self.core.audio.shared();
        let p = paleta();

        self.cabecera(ui, &p, &view);

        if self.mostrar_registro {
            self.panel_registro(ui, &p, &view);
        }
        if view.fase == Fase::EnSala {
            self.barra_control(ui, &p, &view, &audio);
        }

        let area = ui.available_rect_before_wrap();
        let ancho = (area.width() - 2.0 * MARGEN).clamp(280.0, ANCHO_MAX);
        let x = area.left() + ((area.width() - ancho) / 2.0).max(0.0);
        let rect = egui::Rect::from_min_size(
            pos2(x, area.top() + MARGEN),
            vec2(ancho, (area.height() - 2.0 * MARGEN).max(200.0)),
        );

        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());

                    if let Some(aviso) = &view.aviso {
                        self.banner_aviso(ui, &p, aviso);
                        ui.add_space(4.0);
                    }

                    match view.fase {
                        Fase::Lobby => self.vista_lobby(ui, &p, &view, &audio),
                        Fase::Uniendo => self.vista_uniendo(ui, &p, &view, &audio),
                        Fase::EnSala => self.vista_sala(ui, &p, &view, &audio),
                    }
                });
        });

        let ctx = ui.ctx().clone();
        self.mostrar_confirmacion(&ctx, &view, &p);

        // La interfaz se repinta sola aunque no lleguen eventos: así avanzan
        // los medidores, los avisos temporales y los botones "¡Copiado!".
        ui.ctx().request_repaint_after(REPINTADO);
    }
}
