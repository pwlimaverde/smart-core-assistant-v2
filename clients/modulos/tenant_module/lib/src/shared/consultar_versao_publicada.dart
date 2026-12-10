import 'package:dependencies_module/dependencies_module.dart';

import '../features/versao/domain/versao_do_app.dart';

/// A última versão do app publicada no feed do [canal] (`beta`/`stable`).
///
/// Mora aqui pelo mesmo motivo de `buscarContatosDoTenant`: o caso de uso é
/// deste módulo, e quem decide o que fazer com a resposta (baixar e reiniciar
/// pelo Velopack) é o app do tenant, que compõe tudo.
///
/// `null` quando não dá para saber: sem sessão (o RPC exige login), servidor
/// fora do ar, ou um servidor que ainda não conhece o campo `versao` (a
/// resposta chega vazia). Quem chama trata `null` como "pergunte de outro
/// jeito", nunca como "está em dia".
Future<String?> consultarVersaoPublicada(String canal) async {
  if (!GetIt.instance.isRegistered<ConsultarVersaoUsecase>()) return null;
  final resultado = await inject<ConsultarVersaoUsecase>()(
    ConsultarVersaoParameters(canal: canal),
  );
  return switch (resultado) {
    Success(:final value) when value.versao.isNotEmpty => value.versao,
    _ => null,
  };
}
