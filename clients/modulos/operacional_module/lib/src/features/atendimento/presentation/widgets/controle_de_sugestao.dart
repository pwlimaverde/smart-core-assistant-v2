import 'package:design_system_module/design_system_module.dart';
import 'package:flutter/material.dart';

import '../../domain/model/sugestao_escrita.dart';
import '../controllers/sugestao_escrita_controller.dart';

/// Plano 46 — o menu de ajuda à escrita, ao lado das abas do compositor: a
/// sugestão por IA e a correção automática local.
class ControleDeSugestao extends StatelessWidget {
  /// Nulo quando não há IA aqui (empresa bloqueou, servidor antigo ou nota
  /// interna): sobra só a correção automática.
  final SugestaoEscritaEstado? estado;
  final void Function({required bool ligada, required bool todas}) aoDefinir;
  final bool correcaoLigada;
  final VoidCallback aoAlternarCorrecao;

  const ControleDeSugestao({
    super.key,
    required this.estado,
    required this.aoDefinir,
    required this.correcaoLigada,
    required this.aoAlternarCorrecao,
  });

  List<PopupMenuEntry<VoidCallback>> _itensDaSugestao(bool ligada) {
    // Já vale para todas: oferecer de novo a mesma escolha não faria nada.
    final valeParaTodas =
        estado?.preferencia?.origem == OrigemDaPreferencia.usuario;
    return [
      CheckedPopupMenuItem(
        value: () => aoDefinir(ligada: !ligada, todas: false),
        checked: ligada,
        child: const Text('Nesta conversa'),
      ),
      for (final (escolha, rotulo) in [
        (true, 'Ligar em todas as minhas conversas'),
        (false, 'Desligar em todas as minhas conversas'),
      ])
        if (!(valeParaTodas && ligada == escolha))
          PopupMenuItem(
            value: () => aoDefinir(ligada: escolha, todas: true),
            child: Text(rotulo),
          ),
      const PopupMenuDivider(),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final comIa = estado != null;
    final ligada = comIa ? estado!.ligada : correcaoLigada;
    final cor = ligada ? colors.accentHover : colors.fgMuted;
    final rotulo = comIa ? 'Sugestões' : 'Correção';
    // Abrir o menu não conta como sair do campo de texto.
    return TextFieldTapRegion(
      child: PopupMenuButton<VoidCallback>(
        tooltip: '$rotulo: ${ligada ? 'ligada' : 'desligada'}',
        onSelected: (acao) => acao(),
        itemBuilder: (_) => [
          if (comIa) ..._itensDaSugestao(ligada),
          CheckedPopupMenuItem(
            value: aoAlternarCorrecao,
            checked: correcaoLigada,
            child: const Text('Correção automática'),
          ),
        ],
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 6),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (estado?.fase == FaseDaSugestao.pedindo)
                SizedBox.square(
                  dimension: 11,
                  child: CircularProgressIndicator(
                    strokeWidth: 1.5,
                    color: cor,
                  ),
                )
              else
                Icon(
                  comIa ? Icons.auto_awesome_outlined : Icons.spellcheck,
                  size: 13,
                  color: cor,
                ),
              const SizedBox(width: 5),
              Flexible(
                child: Text(
                  rotulo,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(fontSize: 11.5, color: cor),
                ),
              ),
              Icon(Icons.arrow_drop_down, size: 16, color: cor),
            ],
          ),
        ),
      ),
    );
  }
}
