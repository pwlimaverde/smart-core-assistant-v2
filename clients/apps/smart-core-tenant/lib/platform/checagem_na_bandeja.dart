import 'dart:async';

import 'package:flutter/widgets.dart';

import 'update_checker.dart';

/// Intervalo entre as consultas ao feed com o app vivo na bandeja.
const kIntervaloDaChecagemNaBandeja = Duration(hours: 4);

/// Com a bandeja, o X só oculta a janela e abrir o app de novo traz a mesma
/// instância: a checagem da subida pode não rodar por dias. Esta agenda uma
/// consulta periódica ao feed, aplicada só com a janela oculta (estado
/// `hidden`), para a reinicialização do Velopack não interromper quem está
/// atendendo.
///
/// [estadoAtual] existe para os testes; o padrão lê o `WidgetsBinding`.
Timer agendarChecagemNaBandeja(
  UpdateChecker checker, {
  Duration intervalo = kIntervaloDaChecagemNaBandeja,
  AppLifecycleState? Function()? estadoAtual,
}) {
  final lerEstado = estadoAtual ?? () => WidgetsBinding.instance.lifecycleState;
  var rodando = false;
  return Timer.periodic(intervalo, (_) async {
    if (rodando || lerEstado() != AppLifecycleState.hidden) return;
    rodando = true;
    try {
      await checker.verificar();
    } finally {
      rodando = false;
    }
  });
}
